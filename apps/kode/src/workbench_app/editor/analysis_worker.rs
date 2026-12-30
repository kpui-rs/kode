// @author kongweiguang
#![deny(unsafe_code)]

//! Single workbench-wide background worker for full-document folding and outline analysis.
//!
//! The worker keeps at most one pending job per document in a `Mutex + Condvar` slot map so
//! rapid edits replace snapshots instead of queueing unbounded work. Each job carries its exact
//! revision, content generation, and grammar generation; the UI discards stale results.

#[cfg(test)]
#[path = "analysis/worker_cancel_tests.rs"]
mod cancel_tests;
#[path = "analysis/worker_engine.rs"]
mod engine;
#[path = "analysis/worker_job.rs"]
mod job;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use kode_buffer::PieceTreeSnapshot;
use kode_core::services::DocumentId;
use kode_editor::{FoldingMap, GrammarRegistry};

use self::engine::{WorkerShared, lock_state, worker_main};
use super::outline::OutlineIndex;
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::syntax::highlight::{HighlightChunk, SyntaxHighlightJob};
use crate::workbench_app::syntax::treesitter::SyntaxEngineConfig;

/// Maximum time `shutdown` waits for an in-flight pass before detaching the worker thread.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(500);
/// Generous bounded wait before process exit so Tree-sitter DLLs and CRT state tear down safely.
const EXIT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// One immutable source revision scheduled for background folding and outline analysis.
#[derive(Debug)]
pub(crate) struct AnalysisJob {
    pub(crate) document_id: DocumentId,
    pub(crate) document_revision: u64,
    pub(crate) content_generation: u64,
    pub(crate) language_id: String,
    pub(crate) grammar_generation: u64,
    pub(crate) snapshot: PieceTreeSnapshot,
    /// Debounce deadline; `None` makes the job immediately eligible and also drives explicit flush.
    pub(crate) due_at: Option<Instant>,
    #[cfg(test)]
    pub(crate) panic_for_test: bool,
}

/// Completed analysis carrying the exact identity that produced it plus optional failure detail.
#[derive(Debug)]
pub(crate) struct AnalysisResult {
    pub(crate) document_id: DocumentId,
    pub(crate) document_revision: u64,
    pub(crate) content_generation: u64,
    pub(crate) grammar_generation: u64,
    pub(crate) folding: Option<FoldingMap>,
    pub(crate) outline: Option<OutlineIndex>,
    pub(crate) error: Option<String>,
    #[cfg(test)]
    pub(crate) source_text: Option<Arc<str>>,
}

/// Batch drained from the worker on one UI poll; `failure` is reported exactly once.
#[derive(Debug, Default)]
pub(crate) struct AnalysisPoll {
    pub(crate) results: Vec<AnalysisResult>,
    pub(crate) chunks: Vec<HighlightChunk>,
    pub(crate) failure: Option<String>,
}

/// Handle to the single analysis thread and its shared coalescing state.
pub(crate) struct AnalysisWorker {
    shared: Arc<WorkerShared>,
    join: Option<std::thread::JoinHandle<()>>,
    done_rx: Option<Receiver<()>>,
}

impl std::fmt::Debug for AnalysisWorker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AnalysisWorker")
            .field("alive", &self.is_alive())
            .finish()
    }
}

impl AnalysisWorker {
    /// Spawns the single named worker thread; spawn failure degrades to a one-shot failure report.
    pub(crate) fn spawn(grammars: Arc<GrammarRegistry>) -> Self {
        Self::spawn_with_syntax_config(grammars, SyntaxEngineConfig::default_dirs())
    }

    /// Spawns the worker with explicit Tree-sitter grammar and query directories.
    pub(crate) fn spawn_with_syntax_config(
        grammars: Arc<GrammarRegistry>,
        syntax_config: SyntaxEngineConfig,
    ) -> Self {
        let shared = Arc::new(WorkerShared::new());
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let thread_shared = Arc::clone(&shared);
        match std::thread::Builder::new()
            .name("kode-analysis-worker".to_owned())
            .spawn(move || worker_main(thread_shared, grammars, syntax_config, done_tx))
        {
            Ok(join) => Self {
                shared,
                join: Some(join),
                done_rx: Some(done_rx),
            },
            Err(error) => {
                let mut state = lock_state(&shared.state);
                state.failed = true;
                state.failure = Some(format!("analysis worker thread spawn failed: {error}"));
                drop(state);
                Self {
                    shared,
                    join: None,
                    done_rx: None,
                }
            }
        }
    }

    /// Installs the host wake handle and signals once if an early failure is already waiting.
    pub(crate) fn set_wake_handle(&self, wake: AsyncWakeHandle) {
        let notify = {
            let mut state = lock_state(&self.shared.state);
            let pending_delivery = !state.results.is_empty() || state.failure.is_some();
            state.wake = Some(wake.clone());
            pending_delivery.then_some(wake)
        };
        if let Some(wake) = notify {
            wake.notify();
        }
    }

    /// Replaces the latest pending job for its document and cancels any superseded in-flight pass.
    pub(crate) fn submit(&self, job: AnalysisJob) {
        if self.shared.stop.load(Ordering::Acquire) {
            return;
        }
        let mut state = lock_state(&self.shared.state);
        if state.failed {
            return;
        }
        let document_id = job.document_id;
        if let Some(previous) = state.pending.remove(&document_id) {
            previous.cancellation.cancel();
        }
        if state.in_flight_document == Some(document_id)
            && let Some(token) = state.in_flight_cancel.as_ref()
        {
            token.store(true, Ordering::Release);
        }
        let cancellation = state.next_cancellation(document_id);
        state.sequence = state.sequence.wrapping_add(1);
        let sequence = state.sequence;
        state.pending.insert(
            document_id,
            engine::PendingJob {
                job,
                cancellation,
                sequence,
            },
        );
        self.shared.condvar.notify_all();
    }

    /// Submits one coalesced syntax highlight job for the worker-owned Tree-sitter tree.
    pub(crate) fn submit_syntax(&self, job: SyntaxHighlightJob) {
        if self.shared.stop.load(Ordering::Acquire) {
            return;
        }
        let mut state = lock_state(&self.shared.state);
        if state.failed {
            return;
        }
        let document_id = job.document_id;
        if let Some(previous) = state.pending_syntax.remove(&document_id) {
            previous.cancel.store(true, Ordering::Release);
        }
        if state.in_flight_syntax_document == Some(document_id)
            && let Some(token) = state.in_flight_syntax_cancel.as_ref()
        {
            token.store(true, Ordering::Release);
        }
        state.syntax_sequence = state.syntax_sequence.wrapping_add(1);
        let sequence = state.syntax_sequence;
        state.pending_syntax.insert(
            document_id,
            engine::PendingSyntaxJob {
                job,
                cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                sequence,
            },
        );
        self.shared.condvar.notify_all();
    }

    /// Marks the active document so its due job is selected before background MRU work.
    pub(crate) fn set_active_document(&self, document_id: Option<DocumentId>) {
        let mut state = lock_state(&self.shared.state);
        if state.active_document != document_id {
            state.active_document = document_id;
            self.shared.condvar.notify_all();
        }
    }

    /// Drops pending, in-flight, and completed work for one document when it closes.
    pub(crate) fn cancel_document(&self, document_id: DocumentId) {
        let mut state = lock_state(&self.shared.state);
        if let Some(entry) = state.pending.remove(&document_id) {
            entry.cancellation.cancel();
        }
        if state.in_flight_document == Some(document_id)
            && let Some(token) = state.in_flight_cancel.as_ref()
        {
            token.store(true, Ordering::Release);
        }
        state.retire_generation(document_id);
        if let Some(entry) = state.pending_syntax.remove(&document_id) {
            entry.cancel.store(true, Ordering::Release);
        }
        if state.in_flight_syntax_document == Some(document_id)
            && let Some(token) = state.in_flight_syntax_cancel.as_ref()
        {
            token.store(true, Ordering::Release);
        }
        state.syntax_results.remove(&document_id);
        state.results.remove(&document_id);
        self.shared.condvar.notify_all();
    }

    /// Drops every pending, in-flight, or completed job whose document is no longer open.
    pub(crate) fn cancel_missing(&self, keep: &BTreeSet<DocumentId>) {
        let mut state = lock_state(&self.shared.state);
        let stale: Vec<DocumentId> = state
            .pending
            .keys()
            .copied()
            .filter(|document_id| !keep.contains(document_id))
            .collect();
        for document_id in stale {
            if let Some(entry) = state.pending.remove(&document_id) {
                entry.cancellation.cancel();
            }
        }
        if let Some(document_id) = state.in_flight_document
            && !keep.contains(&document_id)
            && let Some(token) = state.in_flight_cancel.as_ref()
        {
            token.store(true, Ordering::Release);
        }
        state.retire_missing_generations(keep);
        let stale_syntax: Vec<DocumentId> = state
            .pending_syntax
            .keys()
            .copied()
            .filter(|document_id| !keep.contains(document_id))
            .collect();
        for document_id in stale_syntax {
            if let Some(entry) = state.pending_syntax.remove(&document_id) {
                entry.cancel.store(true, Ordering::Release);
            }
        }
        if let Some(document_id) = state.in_flight_syntax_document
            && !keep.contains(&document_id)
            && let Some(token) = state.in_flight_syntax_cancel.as_ref()
        {
            token.store(true, Ordering::Release);
        }
        state
            .results
            .retain(|document_id, _| keep.contains(document_id));
        state
            .syntax_results
            .retain(|document_id, _| keep.contains(document_id));
        self.shared.condvar.notify_all();
    }

    /// Clears a job's debounce deadline so the next worker turn processes it immediately.
    pub(crate) fn flush_document(&self, document_id: DocumentId) {
        let mut state = lock_state(&self.shared.state);
        if let Some(entry) = state.pending.get_mut(&document_id) {
            entry.job.due_at = None;
        }
        self.shared.condvar.notify_all();
    }

    /// Reports whether the worker still owns pending, in-flight, or undrained work for a document.
    pub(crate) fn has_work_for(&self, document_id: DocumentId) -> bool {
        if self.shared.stop.load(Ordering::Acquire) {
            return false;
        }
        let state = lock_state(&self.shared.state);
        if state.failed || state.failure.is_some() {
            return false;
        }
        state.pending.contains_key(&document_id)
            || state.in_flight_document == Some(document_id)
            || state.results.contains_key(&document_id)
    }

    /// Reports whether any document still has pending, in-flight, or undrained analysis work.
    #[cfg(test)]
    pub(crate) fn has_work(&self) -> bool {
        let state = lock_state(&self.shared.state);
        !state.pending.is_empty() || state.in_flight_document.is_some() || !state.results.is_empty()
    }

    /// Returns how many per-document pending slots are occupied for coalescing assertions.
    #[cfg(test)]
    pub(crate) fn pending_count(&self) -> usize {
        lock_state(&self.shared.state).pending.len()
    }

    /// Returns the document currently being analyzed for deterministic cancellation tests.
    #[cfg(test)]
    pub(crate) fn in_flight_for_test(&self) -> Option<DocumentId> {
        lock_state(&self.shared.state).in_flight_document
    }

    /// Returns how many analysis passes began executing on the worker thread.
    #[cfg(test)]
    pub(crate) fn started_passes_for_test(&self) -> u64 {
        self.shared.started_passes.load(Ordering::Acquire)
    }

    /// Returns how many analysis results were published by the worker thread.
    #[cfg(test)]
    pub(crate) fn published_passes_for_test(&self) -> u64 {
        self.shared.published_passes.load(Ordering::Acquire)
    }

    /// Returns how many per-document generation counters are currently tracked.
    #[cfg(test)]
    pub(crate) fn latest_generations_len_for_test(&self) -> usize {
        lock_state(&self.shared.state).latest_generations.len()
    }

    /// Returns whether the worker thread already died or recorded a panic failure.
    pub(crate) fn is_failed(&self) -> bool {
        let state = lock_state(&self.shared.state);
        state.failed || state.failure.is_some()
    }

    /// Reports whether the worker thread handle is still running.
    pub(crate) fn is_alive(&self) -> bool {
        self.join.as_ref().is_some_and(|join| !join.is_finished())
    }

    /// Drains completed results and reports an unexpected thread exit exactly once.
    pub(crate) fn poll(&self) -> AnalysisPoll {
        let finished = self
            .join
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished);
        let mut state = lock_state(&self.shared.state);
        if finished
            && !self.shared.stop.load(Ordering::Acquire)
            && !state.failed
            && state.failure.is_none()
        {
            engine::mark_unexpected_exit(&mut state);
        }
        let failure = state.failure.take();
        let results = std::mem::take(&mut state.results).into_values().collect();
        let mut chunks = Vec::new();
        for (_, mut batch) in std::mem::take(&mut state.syntax_results) {
            chunks.append(&mut batch);
        }
        AnalysisPoll {
            results,
            chunks,
            failure,
        }
    }

    /// Requests stop, cancels in-flight work, and waits a bounded interval before detaching.
    pub(crate) fn shutdown(&mut self) {
        self.shutdown_with_timeout(SHUTDOWN_TIMEOUT);
    }

    /// Requests stop and waits up to `EXIT_SHUTDOWN_TIMEOUT` so no worker outlives process exit.
    pub(crate) fn shutdown_for_exit(&mut self) {
        self.shutdown_with_timeout(EXIT_SHUTDOWN_TIMEOUT);
    }

    fn shutdown_with_timeout(&mut self, timeout: Duration) {
        self.shared.stop.store(true, Ordering::Release);
        {
            let mut state = lock_state(&self.shared.state);
            for (_, entry) in state.pending.drain() {
                entry.cancellation.cancel();
            }
            for (_, entry) in state.pending_syntax.drain() {
                entry.cancel.store(true, Ordering::Release);
            }
            if let Some(token) = state.in_flight_cancel.take() {
                token.store(true, Ordering::Release);
            }
            if let Some(token) = state.in_flight_syntax_cancel.take() {
                token.store(true, Ordering::Release);
            }
            state.retire_all_generations();
            state.wake = None;
            self.shared.condvar.notify_all();
        }
        let finished = match self.done_rx.take() {
            Some(done_rx) => match done_rx.recv_timeout(timeout) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => true,
                Err(mpsc::RecvTimeoutError::Timeout) => false,
            },
            None => false,
        };
        if finished && let Some(join) = self.join.take() {
            let _ = join.join();
        } else {
            // Bounded shutdown detaches rather than blocking the UI on an in-flight lex pass.
            self.join.take();
        }
    }
}

impl Drop for AnalysisWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl AnalysisResult {
    /// Builds an empty result for documents skipped by the snapshot size budget.
    pub(super) fn empty(job: &AnalysisJob) -> Self {
        Self::from_parts(job, None, None, None)
    }

    /// Builds a result carrying folding and outline products from one shared lex pass.
    pub(super) fn success(job: &AnalysisJob, folding: FoldingMap, outline: OutlineIndex) -> Self {
        Self::from_parts(job, Some(folding), Some(outline), None)
    }

    /// Builds a result carrying an analysis failure string for the active document identity.
    pub(super) fn error(job: &AnalysisJob, error: String) -> Self {
        Self::from_parts(job, None, None, Some(error))
    }

    /// Shared constructor keeping all identity fields stamped consistently.
    fn from_parts(
        job: &AnalysisJob,
        folding: Option<FoldingMap>,
        outline: Option<OutlineIndex>,
        error: Option<String>,
    ) -> Self {
        Self {
            document_id: job.document_id,
            document_revision: job.document_revision,
            content_generation: job.content_generation,
            grammar_generation: job.grammar_generation,
            folding,
            outline,
            error,
            #[cfg(test)]
            source_text: None,
        }
    }
}
