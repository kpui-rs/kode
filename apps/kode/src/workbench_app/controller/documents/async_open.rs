// @author kongweiguang
#![deny(unsafe_code)]

//! True non-blocking open for large or slow-disk files.
//!
//! A placeholder tab is created immediately and the worker thread opens the
//! `TextBuffer` (automatically selecting `PagedReadOnlyMmap` for files >= 32 MiB)
//! and computes its streaming 64 KiB `DiskStamp` via `stamp_file_streaming`.
//! Zero `std::fs::read` executes on either the UI thread or the worker thread.
//! Closing the placeholder before completion cancels the job and drops any
//! buffered result so late workers never re-open a closed tab.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use kode_buffer::save_reload::{DiskStamp, stamp_file_streaming};
use kode_buffer::{DocumentId as BufferDocumentId, TextBuffer};
use kode_core::services::ViewId;

use super::super::KodeWorkbench;
use super::super::workspace_dialog_state::LoadingOpen;

/// Files at or above this size are opened through the async (loading-tab) path.
pub(crate) const ASYNC_OPEN_THRESHOLD_BYTES: u64 = 4 * 1024 * 1024;

static NEXT_OPEN_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Pre-opened buffer and streaming disk fingerprint handed off from the worker thread.
struct ReadyOpenPayload {
    canonical_path: PathBuf,
    relative_path: String,
    buffer: TextBuffer,
    stamp: DiskStamp,
}

type ReadyMap = BTreeMap<u64, ReadyOpenPayload>;

fn ready_opens() -> &'static Mutex<ReadyMap> {
    static READY: OnceLock<Mutex<ReadyMap>> = OnceLock::new();
    READY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn cancel_flags() -> &'static Mutex<BTreeMap<u64, Arc<AtomicBool>>> {
    static FLAGS: OnceLock<Mutex<BTreeMap<u64, Arc<AtomicBool>>>> = OnceLock::new();
    FLAGS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn cancel_token(token: u64) {
    if let Ok(mut flags) = cancel_flags().lock()
        && let Some(flag) = flags.remove(&token)
    {
        flag.store(true, Ordering::Release);
    }
    if let Ok(mut ready) = ready_opens().lock() {
        ready.remove(&token);
    }
}

fn take_ready(token: u64) -> Option<ReadyOpenPayload> {
    if let Ok(mut flags) = cancel_flags().lock() {
        flags.remove(&token);
    }
    ready_opens().lock().ok()?.remove(&token)
}

impl KodeWorkbench {
    /// Returns whether `view` is a still-loading placeholder tab.
    pub(crate) fn active_view_is_loading_open(&self) -> bool {
        self.registry
            .active_view()
            .is_some_and(|view| self.w8.loading_opens.contains_key(&view))
    }

    /// Returns whether `view` is a loading placeholder (used by tests).
    #[cfg(test)]
    pub(crate) fn is_view_loading_open(&self, view: ViewId) -> bool {
        self.w8.loading_opens.contains_key(&view)
    }

    /// Returns whether a file should go through the async open path.
    pub(crate) fn should_open_async(&self, relative_path: &str) -> bool {
        std::fs::metadata(self.root.join(relative_path))
            .map(|meta| meta.is_file() && meta.len() >= ASYNC_OPEN_THRESHOLD_BYTES)
            .unwrap_or(false)
    }

    /// Begins an asynchronous open, returning the placeholder view shown immediately.
    ///
    /// Deduplicates concurrent opens for the same relative path and never executes
    /// full-file `std::fs::read` on either the UI thread or the worker thread.
    pub(crate) fn open_file_async(&mut self, relative_path: &str) -> Result<ViewId, String> {
        let requested = self.root.join(relative_path);
        let path = std::fs::canonicalize(&requested)
            .map_err(|error| format!("document could not be opened: {error}"))?;
        if !path.starts_with(&self.root) || !path.is_file() {
            return Err("document path is outside the active workspace".to_string());
        }
        let normalized_rel = path
            .strip_prefix(&self.root)
            .map_err(|_| "document path is outside the active workspace".to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        // Already-open files focus synchronously (preferring the active split pane).
        if let Some(existing) = self.existing_view_for_path_in_active_group(&path) {
            self.registry
                .focus_view(existing)
                .map_err(|error| format!("document view focus failed: {error}"))?;
            self.sync_split_after_view_change();
            self.refresh_active_document()?;
            self.sync_cursor_from_active_view();
            return Ok(existing);
        }
        if let Some(existing) = self
            .registry
            .focus_existing_file(&path)
            .map_err(|error| format!("document view focus failed: {error}"))?
        {
            self.sync_split_after_view_change();
            self.refresh_active_document()?;
            self.sync_cursor_from_active_view();
            return Ok(existing.view_id());
        }
        // Focus the existing placeholder if an async open for this file is already in flight.
        if let Some((&existing_view, _)) = self
            .w8
            .loading_opens
            .iter()
            .find(|(_, entry)| entry.relative_path == normalized_rel)
        {
            let _ = self.registry.focus_view(existing_view);
            return Ok(existing_view);
        }
        let token = NEXT_OPEN_TOKEN.fetch_add(1, Ordering::Relaxed);
        let doc_id = self.registry.allocate_document_id().raw();
        if doc_id == 0 {
            return Err("document id allocator exhausted".to_string());
        }
        let serial = 1_000_000_u64.saturating_add(token);
        self.registry
            .open_untitled(serial, "")
            .map_err(|error| format!("loading tab could not be created: {error}"))?;
        let view = self
            .registry
            .active_view()
            .ok_or_else(|| "loading tab has no view".to_string())?;
        if let Err(error) = self.spawn_async_open_worker(view, path, normalized_rel, token, doc_id) {
            self.w8.loading_opens.remove(&view);
            let _ = self.registry.close_view(view);
            return Err(error);
        }
        self.sync_split_after_view_change();
        self.refresh_active_document()?;
        Ok(view)
    }

/// Cancels and removes all in-flight async-open entries owned by this workbench.
    ///
    /// Called during workspace switch and watcher teardown so neither `ready_opens()` nor
    /// `cancel_flags()` can retain stale entries or open `TextBuffer` handles across roots.
    pub(crate) fn cancel_all_async_opens(&mut self) {
        let tokens: Vec<u64> = self
            .w8
            .loading_opens
            .values()
            .map(|entry| entry.token)
            .collect();
        self.w8.loading_opens.clear();
        for token in tokens {
            cancel_token(token);
        }
        self.w8.sparse_indexer.cancel_all();
    }

    /// Registers the loading placeholder and spawns the background open+stamp worker.
    fn spawn_async_open_worker(
        &mut self,
        view: ViewId,
        path: PathBuf,
        normalized_rel: String,
        token: u64,
        doc_id: u64,
    ) -> Result<(), String> {
        let display = normalized_rel
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&normalized_rel)
            .to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        if let Ok(mut flags) = cancel_flags().lock() {
            flags.insert(token, Arc::clone(&cancelled));
        }
        self.w8.loading_opens.insert(
            view,
            LoadingOpen {
                relative_path: normalized_rel.clone(),
                display_name: display,
                token,
                rx,
            },
        );
        let wake = self.wake.clone();
        let spawn = std::thread::Builder::new()
            .name("kode-async-open".to_owned())
            .spawn(move || {
                let result = open_buffer_and_stamp_off_thread(
                    path,
                    normalized_rel,
                    doc_id,
                    &cancelled,
                );
                let status = match result {
                    Ok(Some(payload)) => {
                        if !cancelled.load(Ordering::Acquire) {
                            if let Ok(mut ready) = ready_opens().lock() {
                                ready.insert(token, payload);
                            }
                            Ok(())
                        } else {
                            Err("open cancelled".to_string())
                        }
                    }
                    Ok(None) => Err("open cancelled".to_string()),
                    Err(error) => Err(error),
                };
                // If `LoadingOpen.rx` was already dropped (tab closed or workbench dropped /
                // switched root), immediately reclaim the staged buffer and cancel flag so
                // process-wide maps never leak entries across project switches.
                if tx.send((token, status)).is_err() || cancelled.load(Ordering::Acquire) {
                    cancel_token(token);
                }
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
        if spawn.is_err() {
            cancel_token(token);
            return Err("async open worker could not start".to_string());
        }
        Ok(())
    }

    /// Drains completed async-open jobs, adopting streaming `DiskStamp` without UI `fs::read`.
    ///
    /// Cancelled placeholders (removed from `loading_opens`) cancel their token and drop any
    /// staged worker payload so late results never re-open a closed tab or leak memory.
    pub(crate) fn poll_async_opens(&mut self) -> bool {
        let mut ready: Vec<(ViewId, u64, String, Result<(), String>)> = Vec::new();
        for (&view, entry) in &self.w8.loading_opens {
            match entry.rx.try_recv() {
                Ok((_, result)) => {
                    ready.push((view, entry.token, entry.relative_path.clone(), result));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    ready.push((
                        view,
                        entry.token,
                        entry.relative_path.clone(),
                        Err("open cancelled".to_string()),
                    ));
                }
            }
        }
        let mut changed = false;
        for (view, token, relative, result) in ready {
            if self.w8.loading_opens.remove(&view).is_none() {
                cancel_token(token);
                continue;
            }
            let payload = take_ready(token);
            match (result, payload) {
                (Ok(()), Some(ready_payload)) => {
                    if self.finalize_async_open(ready_payload, view).is_ok() {
                        changed = true;
                    } else {
                        let _ = self.close_view(view);
                        if let Err(error) = self.open_file_deferred_git(&relative) {
                            self.push_service_error(error);
                        } else {
                            changed = true;
                        }
                    }
                }
                (Ok(()), None) => {
                    let _ = self.close_view(view);
                    self.push_service_error("async open payload missing".to_string());
                    changed = true;
                }
                (Err(error), _) => {
                    let _ = self.close_view(view);
                    self.push_service_error(error);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Installs the opened document using the worker's pre-computed streaming `DiskStamp`
    /// so the UI thread never calls `read_disk_stamp` (`fs::read`), swapping out `placeholder`
    /// in-place inside `w8.split` so split mode never collapses mid-transition.
    fn finalize_async_open(
        &mut self,
        payload: ReadyOpenPayload,
        placeholder: ViewId,
    ) -> Result<(), String> {
        let ReadyOpenPayload {
            canonical_path,
            relative_path,
            buffer,
            stamp,
        } = payload;
        let (real_view, doc_id) = match self.existing_view_for_path_in_active_group(&canonical_path) {
            Some(existing_in_group) => {
                self.registry
                    .focus_view(existing_in_group)
                    .map_err(|error| format!("document view focus failed: {error}"))?;
                let doc_id = self
                    .registry
                    .view(existing_in_group)
                    .map(|v| v.document_id())
                    .ok_or_else(|| "focused view no longer exists".to_string())?;
                (existing_in_group, doc_id)
            }
            None => match self
                .registry
                .focus_existing_file(&canonical_path)
                .map_err(|error| format!("document view focus failed: {error}"))?
            {
                Some(existing) => (existing.view_id(), existing.document_id()),
                None => {
                    let opened = self
                        .registry
                        .adopt_open_file(&canonical_path, relative_path, buffer)
                        .map_err(|error| {
                            format!("document buffer could not be adopted: {error}")
                        })?;
                    self.w8.disk_stamps.insert(opened.document_id(), stamp);
                    (opened.view_id(), opened.document_id())
                }
            },
        };
        self.replace_placeholder_in_split(placeholder, real_view);
        let _ = self.registry.close_view(placeholder);
        self.remove_view_state(placeholder);
        let _ = self.registry.focus_view(real_view);
        self.schedule_sparse_index(doc_id);
        self.sync_split_after_view_change();
        self.request_lsp_auto_start();
        self.refresh_active_document_with_git(false)?;
        self.sync_markdown_preview_for_active();
        self.sync_cursor_from_active_view();
        self.bump_tabs_gen();
        self.schedule_git_refresh(doc_id);
        Ok(())
    }
}

/// Opens `TextBuffer` (mmap/paged >= 32 MiB) and computes streaming `DiskStamp` off-thread.
fn open_buffer_and_stamp_off_thread(
    path: PathBuf,
    relative_path: String,
    doc_id: u64,
    cancelled: &AtomicBool,
) -> Result<Option<ReadyOpenPayload>, String> {
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let buffer = TextBuffer::open_recovering(&path, BufferDocumentId::new(doc_id))
        .map_err(|error| format!("document could not be opened: {error}"))?;
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let stamp = stamp_file_streaming(&path)
        .map_err(|error| format!("document fingerprint failed: {error}"))?;
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    Ok(Some(ReadyOpenPayload {
        canonical_path: path,
        relative_path,
        buffer,
        stamp,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn scratch_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-dd05-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn cancel_all_async_opens_reclaims_ready_and_cancel_maps() {
        let dir = scratch_dir("cancel-all");
        let file_path = dir.join("sample.txt");
        std::fs::write(&file_path, "hello world\n").unwrap_or_else(|e| panic!("write: {e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let view = wb.open_file_async("sample.txt").unwrap_or_else(|e| panic!("open: {e}"));
        let token = wb.w8.loading_opens.get(&view).map(|e| e.token).unwrap_or(0);
        assert_ne!(token, 0);
        wb.cancel_all_async_opens();
        assert!(wb.w8.loading_opens.is_empty());
        // Give the worker a brief moment to observe cancellation and exit cleanly.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let has_flag = cancel_flags().lock().is_ok_and(|m| m.contains_key(&token));
            let has_ready = ready_opens().lock().is_ok_and(|m| m.contains_key(&token));
            if !has_flag && !has_ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!cancel_flags().lock().is_ok_and(|m| m.contains_key(&token)));
        assert!(!ready_opens().lock().is_ok_and(|m| m.contains_key(&token)));
        drop(wb);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn async_open_50mb_file_returns_immediately_and_streams_stamp() {
        let dir = scratch_dir("50mb");
        let file_path = dir.join("huge.txt");
        let chunk = "0123456789abcdef\n".repeat(4096); // ~69 KiB
        let mut f = std::fs::File::create(&file_path).unwrap_or_else(|e| panic!("create: {e}"));
        let mut written = 0_u64;
        let target = 50 * 1024 * 1024_u64;
        while written < target {
            f.write_all(chunk.as_bytes()).unwrap_or_else(|e| panic!("write: {e}"));
            written += chunk.len() as u64;
        }
        drop(f);
        let expected_stamp = stamp_file_streaming(&file_path).unwrap_or_else(|e| panic!("stamp: {e}"));

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let start = Instant::now();
        let view = wb.open_file_async("huge.txt").unwrap_or_else(|e| panic!("open: {e}"));
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(50),
            "open_file_async blocked UI thread for {elapsed:?}"
        );
        // Deduplicate concurrent open for the same path while in flight.
        let dup = wb.open_file_async("huge.txt").unwrap_or_else(|e| panic!("dup: {e}"));
        assert_eq!(dup, view);

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut loaded = false;
        while Instant::now() < deadline {
            if wb.poll_async_opens() {
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(loaded, "50 MiB file did not finish async open in time");
        let doc = wb.registry.documents().find(|d| d.display_path() == "huge.txt");
        let doc = doc.unwrap_or_else(|| panic!("huge.txt missing from registry"));
        assert_eq!(doc.buffer().len(), written);
        assert_eq!(wb.w8.disk_stamps.get(&doc.document_id()), Some(&expected_stamp));

        drop(wb);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
