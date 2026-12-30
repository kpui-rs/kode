// @author kongweiguang
#![deny(unsafe_code)]

//! Background progressive sparse-indexing coordinator for large (`>= 32 MiB`) files.
//!
//! Design constraint: file open must stay non-blocking (`< 20 ms`). Each open buffer carrying an
//! incomplete `ProgressiveSparseIndex` spawns one deduplicated worker thread that publishes
//! coarse 256 KiB blocks in small batches and notifies `AsyncWakeHandle` so the viewport and
//! scrollbar expand automatically until the entire file is indexed.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use kode_buffer::TextBuffer;
use kode_core::services::DocumentId;

use super::super::KodeWorkbench;
use crate::fixture::host::AsyncWakeHandle;

/// Coarse 256 KiB blocks published per wake signal (~4 MiB per incremental UI refresh).
const BLOCKS_PER_BATCH: usize = 16;

#[derive(Debug)]
struct ActiveIndexJob {
    cancel: Arc<AtomicBool>,
    rx: Receiver<IndexEvent>,
    last_epoch: u64,
    join: Option<std::thread::JoinHandle<()>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexEvent {
    Progressed { epoch: u64 },
    Finished { epoch: u64 },
    Failed,
}

/// Tracks active background sparse-index workers keyed by `DocumentId`.
#[derive(Debug, Default)]
pub(crate) struct SparseIndexCoordinator {
    jobs: BTreeMap<DocumentId, ActiveIndexJob>,
}

impl Drop for SparseIndexCoordinator {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl SparseIndexCoordinator {
    /// Starts a background indexing worker for `doc_id` if one is not already active.
    pub(crate) fn ensure_started(
        &mut self,
        doc_id: DocumentId,
        buffer: &TextBuffer,
        wake: Option<AsyncWakeHandle>,
    ) {
        if self.jobs.contains_key(&doc_id) {
            return;
        }
        let Some(job) = buffer.sparse_index_job() else {
            return;
        };
        let initial_epoch = job.epoch();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name("kode-sparse-index".to_owned())
            .spawn(move || {
                run_sparse_index_worker(job, worker_cancel, tx, wake);
            });
        if let Ok(join) = spawn {
            self.jobs.insert(
                doc_id,
                ActiveIndexJob {
                    cancel,
                    rx,
                    last_epoch: initial_epoch,
                    join: Some(join),
                },
            );
        }
    }

    /// Drains worker progress events, returning `true` when any document epoch advanced.
    #[cfg(test)]
    pub(crate) fn poll(&mut self) -> bool {
        !self.poll_changed_docs().is_empty()
    }

    /// Drains worker progress events, returning document IDs whose sparse index epoch advanced.
    pub(crate) fn poll_changed_docs(&mut self) -> Vec<DocumentId> {
        let mut changed = Vec::new();
        let mut finished = Vec::new();
        for (&doc_id, entry) in &mut self.jobs {
            let mut doc_changed = false;
            loop {
                match entry.rx.try_recv() {
                    Ok(IndexEvent::Progressed { epoch }) => {
                        if epoch != entry.last_epoch {
                            entry.last_epoch = epoch;
                            doc_changed = true;
                        }
                    }
                    Ok(IndexEvent::Finished { epoch }) => {
                        if epoch != entry.last_epoch {
                            entry.last_epoch = epoch;
                        }
                        doc_changed = true;
                        finished.push(doc_id);
                        break;
                    }
                    Ok(IndexEvent::Failed) | Err(TryRecvError::Disconnected) => {
                        finished.push(doc_id);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            if doc_changed {
                changed.push(doc_id);
            }
        }
        for doc_id in finished {
            if let Some(mut job) = self.jobs.remove(&doc_id)
                && let Some(join) = job.join.take()
            {
                let _ = join.join();
            }
        }
        changed
    }

    /// Signals cancellation and joins every running worker (used on shutdown and root switch).
    pub(crate) fn cancel_all(&mut self) {
        let entries: Vec<_> = std::mem::take(&mut self.jobs).into_values().collect();
        for entry in &entries {
            entry.cancel.store(true, Ordering::Release);
        }
        for mut entry in entries {
            if let Some(join) = entry.join.take() {
                let _ = join.join();
            }
        }
    }

    /// Returns whether a background sparse-index worker is currently active for `doc_id`.
    #[cfg(test)]
    pub(crate) fn is_running(&self, doc_id: DocumentId) -> bool {
        self.jobs.contains_key(&doc_id)
    }
}

fn run_sparse_index_worker(
    job: kode_buffer::buffer::index::seek::SparseIndexJob,
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<IndexEvent>,
    wake: Option<AsyncWakeHandle>,
) {
    loop {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        match job.advance_blocks(BLOCKS_PER_BATCH) {
            Ok(progress) => {
                let epoch = job.epoch();
                if progress.is_complete() {
                    let _ = tx.send(IndexEvent::Finished { epoch });
                    if let Some(handle) = wake.as_ref() {
                        handle.notify();
                    }
                    break;
                }
                if tx.send(IndexEvent::Progressed { epoch }).is_err() {
                    break;
                }
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            }
            Err(_) => {
                let _ = tx.send(IndexEvent::Failed);
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
                break;
            }
        }
    }
}

impl KodeWorkbench {
    /// Schedules background sparse indexing for `doc_id` if its buffer is still incomplete.
    pub(super) fn schedule_sparse_index(&mut self, doc_id: DocumentId) {
        let Some(doc) = self.registry.document(doc_id) else {
            return;
        };
        if doc.buffer().index_progress().is_complete() {
            return;
        }
        let wake = self.wake.clone();
        self.w8
            .sparse_indexer
            .ensure_started(doc_id, doc.buffer(), wake);
    }

    /// Polls background sparse-index jobs, refreshes placeholder folds, and requests repaint.
    pub(crate) fn poll_sparse_indexing(&mut self) -> bool {
        let changed_docs = self.w8.sparse_indexer.poll_changed_docs();
        if changed_docs.is_empty() {
            return false;
        }
        for doc_id in changed_docs {
            if let Some(doc) = self.registry.document(doc_id) {
                let line_count = doc.buffer().line_count();
                self.editor.update_sparse_line_count(doc_id, line_count);
            }
        }
        self.bump_tabs_gen();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, Instant};

    use kode_buffer::MMAP_STRATEGY_THRESHOLD_BYTES;

    use crate::workbench_app::syntax::{LineWindow, visible_editor_lines_window_with_spans};

    #[test]
    fn large_sparse_file_renders_head_lines_immediately_and_wakes_on_index_completion() {
        let dir = std::env::temp_dir().join(format!(
            "kode_w13_sparse_idx_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let path = dir.join("trace_32mb.log");
        {
            let mut file = std::fs::File::create(&path).unwrap_or_else(|e| panic!("create: {e}"));
            let line = format!("{:0>96}\n", "trace_row_payload");
            let batch = line.repeat(512);
            let target = MMAP_STRATEGY_THRESHOLD_BYTES + 256 * 1024;
            let mut written = 0_u64;
            while written < target {
                file.write_all(batch.as_bytes())
                    .unwrap_or_else(|e| panic!("write: {e}"));
                written = written.saturating_add(batch.len() as u64);
            }
        }

        let buffer = TextBuffer::open(&path).unwrap_or_else(|e| panic!("open: {e}"));
        assert!(!buffer.index_progress().is_complete());

        // Frame 1 must expose head-window lines (>= 40) and render 1..=40 immediately before
        // any background sparse-index advance runs.
        assert!(
            buffer.line_count() >= 40,
            "head window must immediately expose >= 40 lines, got {}",
            buffer.line_count()
        );
        let head_count = buffer.line_count();
        let win = LineWindow {
            start_line: 0,
            max_lines: 40,
            start_col: 0,
            max_cols: 120,
            cursor_offset: None,
        };
        let initial_lines =
            visible_editor_lines_window_with_spans(&buffer, "trace_32mb.log", None, win, None)
                .unwrap_or_else(|e| panic!("head lines failed while pending: {e}"));
        assert_eq!(initial_lines.len(), 40);
        for (idx, line) in initial_lines.iter().enumerate() {
            assert_eq!(line.number, idx as u64 + 1);
            assert!(
                line.text.contains("trace_row_payload"),
                "line {} missing payload: {:?}",
                line.number,
                line.text
            );
        }
        assert_eq!(buffer.line_to_offset(0), Ok(kode_buffer::ByteOffset::ZERO));
        assert!(buffer.line_to_offset(39).is_ok());
        assert!(head_count < 100_000, "head count must grow once full index finishes");

        // Background worker must publish all blocks, fire AsyncWakeHandle, and refresh line count.
        let wake = AsyncWakeHandle::default();
        let mut coordinator = SparseIndexCoordinator::default();
        let doc_id = DocumentId::new(901);
        coordinator.ensure_started(doc_id, &buffer, Some(wake.clone()));
        assert!(coordinator.is_running(doc_id));

        let mut woke = false;
        let mut changed = false;
        let deadline = Instant::now() + Duration::from_secs(15);
        while !buffer.index_progress().is_complete() && Instant::now() < deadline {
            woke |= wake.take();
            changed |= coordinator.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        woke |= wake.take();
        changed |= coordinator.poll();
        assert!(buffer.index_progress().is_complete(), "sparse index must finish");
        assert!(woke, "sparse index worker must trigger AsyncWakeHandle");
        assert!(changed, "coordinator poll must signal editor repaint");
        assert!(buffer.line_count() > 100_000, "full line count must be restored");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
