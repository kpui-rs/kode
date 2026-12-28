// @author kongweiguang
#![deny(unsafe_code)]

//! Shared coalescing state, scheduler, and single-pass analysis execution for the worker thread.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

use kode_buffer::ByteOffset;
use kode_core::services::DocumentId;
use kode_editor::{FoldingMap, GrammarRegistry, LocalSymbolIndex, SyntaxProvider};

use super::{AnalysisJob, AnalysisResult};
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::editor::{MAX_ANALYSIS_SNAPSHOT_BYTES, outline::OutlineIndex};

#[derive(Debug)]
pub(super) struct PendingJob {
    pub(super) job: AnalysisJob,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) sequence: u64,
}

#[derive(Debug, Default)]
pub(super) struct WorkerState {
    pub(super) pending: HashMap<DocumentId, PendingJob>,
    pub(super) active_document: Option<DocumentId>,
    pub(super) sequence: u64,
    pub(super) results: BTreeMap<DocumentId, AnalysisResult>,
    pub(super) failure: Option<String>,
    pub(super) failed: bool,
    pub(super) wake: Option<AsyncWakeHandle>,
    pub(super) in_flight_document: Option<DocumentId>,
    pub(super) in_flight_cancel: Option<Arc<AtomicBool>>,
}

pub(super) struct WorkerShared {
    pub(super) state: Mutex<WorkerState>,
    pub(super) condvar: Condvar,
    pub(super) stop: AtomicBool,
}

impl WorkerShared {
    /// Creates an idle worker shared state with stop cleared.
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(WorkerState::default()),
            condvar: Condvar::new(),
            stop: AtomicBool::new(false),
        }
    }
}

/// Recovers poisoned locks so a worker panic cannot cascade into UI-side lock failures.
pub(super) fn lock_state(mutex: &Mutex<WorkerState>) -> MutexGuard<'_, WorkerState> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Marks the worker failed and releases all pending snapshots after an unexpected exit.
pub(super) fn mark_unexpected_exit(state: &mut WorkerState) {
    state.failed = true;
    state.failure = Some("background analysis worker stopped unexpectedly".to_owned());
    for (_, entry) in state.pending.drain() {
        entry.cancel.store(true, Ordering::Release);
    }
    if let Some(token) = state.in_flight_cancel.take() {
        token.store(true, Ordering::Release);
    }
    state.in_flight_document = None;
    state.results.clear();
}

/// Runs the single analysis loop until stop or failure, reporting thread exit through a drop guard.
pub(super) fn worker_main(
    shared: Arc<WorkerShared>,
    grammars: Arc<GrammarRegistry>,
    done: Sender<()>,
) {
    let _exit_guard = WorkerExitGuard {
        shared: Arc::clone(&shared),
        done: Some(done),
    };
    loop {
        let Some((document_id, entry)) = next_job(&shared) else {
            break;
        };
        let result = process_job(&entry.job, &grammars, &entry.cancel, &shared);
        let wake = {
            let mut state = lock_state(&shared.state);
            state.in_flight_document = None;
            state.in_flight_cancel = None;
            if let Some(result) = result
                && !entry.cancel.load(Ordering::Acquire)
                && !shared.stop.load(Ordering::Acquire)
            {
                state.results.insert(document_id, result);
                state.wake.clone()
            } else {
                None
            }
        };
        if let Some(wake) = wake {
            wake.notify();
        }
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
    }
}

/// Waits for the next due job, preferring the active document then MRU background submissions.
fn next_job(shared: &WorkerShared) -> Option<(DocumentId, PendingJob)> {
    let mut state = lock_state(&shared.state);
    loop {
        if shared.stop.load(Ordering::Acquire) || state.failed || state.failure.is_some() {
            return None;
        }
        let now = Instant::now();
        if let Some((document_id, entry)) = take_due_job(&mut state, now) {
            state.in_flight_document = Some(document_id);
            state.in_flight_cancel = Some(Arc::clone(&entry.cancel));
            return Some((document_id, entry));
        }
        let next_due = state
            .pending
            .values()
            .filter_map(|entry| entry.job.due_at)
            .min();
        state = match next_due {
            Some(due) => {
                let timeout = due.saturating_duration_since(Instant::now());
                match shared.condvar.wait_timeout(state, timeout) {
                    Ok((guard, _)) => guard,
                    Err(poison) => poison.into_inner().0,
                }
            }
            None => match shared.condvar.wait(state) {
                Ok(guard) => guard,
                Err(poison) => poison.into_inner(),
            },
        };
    }
}

/// Selects the active document's due job first, otherwise the most recently submitted due job.
fn take_due_job(state: &mut WorkerState, now: Instant) -> Option<(DocumentId, PendingJob)> {
    if let Some(active) = state.active_document
        && let Some(entry) = state.pending.get(&active)
        && entry.job.due_at.is_none_or(|due| due <= now)
    {
        return state.pending.remove(&active).map(|entry| (active, entry));
    }
    let document_id = state
        .pending
        .iter()
        .filter(|(_, entry)| entry.job.due_at.is_none_or(|due| due <= now))
        .max_by_key(|(_, entry)| entry.sequence)
        .map(|(document_id, _)| *document_id)?;
    state
        .pending
        .remove(&document_id)
        .map(|entry| (document_id, entry))
}

/// Signals stop and delivers the done token on both normal exit and thread unwind.
struct WorkerExitGuard {
    shared: Arc<WorkerShared>,
    done: Option<Sender<()>>,
}

impl Drop for WorkerExitGuard {
    fn drop(&mut self) {
        let wake = {
            let mut state = lock_state(&self.shared.state);
            if !self.shared.stop.load(Ordering::Acquire) && !state.failed && state.failure.is_none()
            {
                mark_unexpected_exit(&mut state);
            }
            state.wake.clone()
        };
        if let Some(wake) = wake {
            wake.notify();
        }
        if let Some(done) = self.done.take() {
            let _ = done.send(());
        }
    }
}

/// Converts one immutable snapshot with a shared lex pass for folding and outline publication.
fn process_job(
    job: &AnalysisJob,
    grammars: &GrammarRegistry,
    cancel: &AtomicBool,
    shared: &WorkerShared,
) -> Option<AnalysisResult> {
    if is_cancelled(cancel, shared) {
        return None;
    }
    #[cfg(test)]
    if job.panic_for_test {
        panic!("injected analysis worker panic");
    }
    if job.snapshot.len() > MAX_ANALYSIS_SNAPSHOT_BYTES {
        return Some(AnalysisResult::empty(job));
    }
    let decoded = match read_snapshot_text(job, cancel, shared) {
        Ok(Some(decoded)) => decoded,
        Ok(None) => return None,
        Err(error) => return Some(AnalysisResult::error(job, error)),
    };
    #[cfg(test)]
    let source: Arc<str> = Arc::from(decoded);
    #[cfg(test)]
    let text: &str = &source;
    #[cfg(not(test))]
    let text: &str = &decoded;
    let Some(provider) = grammars.get(&job.language_id) else {
        return Some(AnalysisResult::error(
            job,
            format!("analysis grammar '{}' is not installed", job.language_id),
        ));
    };
    let tokens = match provider.tokenize(text) {
        Ok(tokens) => tokens,
        Err(error) => {
            return Some(AnalysisResult::error(
                job,
                format!("analysis tokenization failed: {error}"),
            ));
        }
    };
    if is_cancelled(cancel, shared) {
        return None;
    }
    let folding = FoldingMap::from_tokenized_source(text, &tokens);
    let symbols = LocalSymbolIndex::from_tokens(provider.language_id(), text, &tokens);
    if is_cancelled(cancel, shared) {
        return None;
    }
    match (folding, symbols) {
        (Ok(folding), Ok(symbols)) => {
            let result = AnalysisResult::success(job, folding, OutlineIndex::from_local(&symbols));
            #[cfg(test)]
            let mut result = result;
            #[cfg(test)]
            {
                result.source_text = Some(Arc::clone(&source));
            }
            Some(result)
        }
        (Err(error), _) | (_, Err(error)) => Some(AnalysisResult::error(
            job,
            format!("analysis folding/outline failed: {error}"),
        )),
    }
}

/// Reads and decodes one immutable snapshot, returning `None` when a newer job superseded it.
fn read_snapshot_text(
    job: &AnalysisJob,
    cancel: &AtomicBool,
    shared: &WorkerShared,
) -> Result<Option<String>, String> {
    let bytes = job
        .snapshot
        .read_range(ByteOffset(0), ByteOffset(job.snapshot.len()))
        .map_err(|error| format!("analysis snapshot read failed: {error}"))?;
    if is_cancelled(cancel, shared) {
        return Ok(None);
    }
    let decoded = String::from_utf8(bytes)
        .map_err(|error| format!("analysis snapshot utf8 failed: {error}"))?;
    if is_cancelled(cancel, shared) {
        return Ok(None);
    }
    Ok(Some(decoded))
}

/// Checks both the superseded-job token and the worker-wide stop flag between long phases.
fn is_cancelled(cancel: &AtomicBool, shared: &WorkerShared) -> bool {
    cancel.load(Ordering::Acquire) || shared.stop.load(Ordering::Acquire)
}
