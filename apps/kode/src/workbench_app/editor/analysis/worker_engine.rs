// @author kongweiguang
#![deny(unsafe_code)]

//! Shared coalescing scheduler plus worker-owned Tree-sitter tree execution.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

use kode_core::services::DocumentId;
use kode_editor::GrammarRegistry;

use super::job::{JobCancellation, process_job, process_syntax_job};
use super::{AnalysisJob, AnalysisResult};
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::syntax::highlight::{HighlightChunk, SyntaxHighlightJob};
use crate::workbench_app::syntax::treesitter::{SyntaxEngineConfig, TreeSitterWorker};

#[derive(Debug)]
pub(super) struct PendingJob {
    pub(super) job: AnalysisJob,
    pub(super) cancellation: JobCancellation,
    pub(super) sequence: u64,
}

#[derive(Debug)]
pub(super) struct PendingSyntaxJob {
    pub(super) job: SyntaxHighlightJob,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) sequence: u64,
}

#[derive(Debug, Default)]
pub(super) struct WorkerState {
    pub(super) pending: HashMap<DocumentId, PendingJob>,
    pub(super) pending_syntax: HashMap<DocumentId, PendingSyntaxJob>,
    pub(super) active_document: Option<DocumentId>,
    pub(super) sequence: u64,
    pub(super) syntax_sequence: u64,
    pub(super) results: BTreeMap<DocumentId, AnalysisResult>,
    pub(super) syntax_results: BTreeMap<DocumentId, Vec<HighlightChunk>>,
    pub(super) failure: Option<String>,
    pub(super) failed: bool,
    pub(super) wake: Option<AsyncWakeHandle>,
    pub(super) latest_generations: HashMap<DocumentId, Arc<AtomicU64>>,
    pub(super) in_flight_document: Option<DocumentId>,
    pub(super) in_flight_cancel: Option<Arc<AtomicBool>>,
    pub(super) in_flight_syntax_document: Option<DocumentId>,
    pub(super) in_flight_syntax_cancel: Option<Arc<AtomicBool>>,
}

impl WorkerState {
    /// Advances the per-document generation counter and returns a lock-free check token.
    pub(super) fn next_cancellation(&mut self, document_id: DocumentId) -> JobCancellation {
        let counter = self
            .latest_generations
            .entry(document_id)
            .or_insert_with(|| Arc::new(AtomicU64::new(0)));
        let generation = counter.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        JobCancellation {
            cancel: Arc::new(AtomicBool::new(false)),
            latest_generation: Arc::clone(counter),
            generation,
        }
    }

    /// Bumps and removes one closed document's generation so reopened ids never collide.
    pub(super) fn retire_generation(&mut self, document_id: DocumentId) {
        if let Some(counter) = self.latest_generations.remove(&document_id) {
            counter.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Bumps and removes generations for every document absent from `keep`.
    pub(super) fn retire_missing_generations(&mut self, keep: &BTreeSet<DocumentId>) {
        let stale: Vec<DocumentId> = self
            .latest_generations
            .keys()
            .copied()
            .filter(|id| !keep.contains(id))
            .collect();
        for id in stale {
            self.retire_generation(id);
        }
    }

    /// Bumps and drains all tracked document generations on stop or unexpected exit.
    pub(super) fn retire_all_generations(&mut self) {
        for (_, counter) in self.latest_generations.drain() {
            counter.fetch_add(1, Ordering::AcqRel);
        }
    }
}

pub(super) struct WorkerShared {
    pub(super) state: Mutex<WorkerState>,
    pub(super) condvar: Condvar,
    pub(super) stop: AtomicBool,
    #[cfg(test)]
    pub(super) started_passes: AtomicU64,
    #[cfg(test)]
    pub(super) published_passes: AtomicU64,
}

impl WorkerShared {
    /// Creates an idle worker shared state with stop cleared.
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(WorkerState::default()),
            condvar: Condvar::new(),
            stop: AtomicBool::new(false),
            #[cfg(test)]
            started_passes: AtomicU64::new(0),
            #[cfg(test)]
            published_passes: AtomicU64::new(0),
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
        entry.cancellation.cancel();
    }
    state.retire_all_generations();
    for (_, entry) in state.pending_syntax.drain() {
        entry.cancel.store(true, Ordering::Release);
    }
    if let Some(token) = state.in_flight_cancel.take() {
        token.store(true, Ordering::Release);
    }
    if let Some(token) = state.in_flight_syntax_cancel.take() {
        token.store(true, Ordering::Release);
    }
    state.in_flight_document = None;
    state.in_flight_syntax_document = None;
    state.results.clear();
    state.syntax_results.clear();
}

enum WorkItem {
    Analysis(DocumentId, PendingJob),
    Syntax(DocumentId, PendingSyntaxJob),
}

/// Runs the single worker loop until stop or failure, reporting thread exit through a drop guard.
pub(super) fn worker_main(
    shared: Arc<WorkerShared>,
    grammars: Arc<GrammarRegistry>,
    syntax_config: SyntaxEngineConfig,
    done: Sender<()>,
) {
    let _exit_guard = WorkerExitGuard {
        shared: Arc::clone(&shared),
        done: Some(done),
    };
    let mut syntax = TreeSitterWorker::new(syntax_config);
    loop {
        let Some(work) = next_job(&shared) else {
            break;
        };
        let wake = match work {
            WorkItem::Analysis(document_id, entry) => {
                #[cfg(test)]
                shared.started_passes.fetch_add(1, Ordering::AcqRel);
                let result = process_job(&entry.job, &grammars, &entry.cancellation, &shared.stop);
                let mut state = lock_state(&shared.state);
                state.in_flight_document = None;
                state.in_flight_cancel = None;
                let wake = if let Some(result) = result
                    && !entry.cancellation.is_superseded(&shared.stop)
                {
                    #[cfg(test)]
                    shared.published_passes.fetch_add(1, Ordering::AcqRel);
                    state.results.insert(document_id, result);
                    state.wake.clone()
                } else {
                    None
                };
                drop(state);
                wake
            }
            WorkItem::Syntax(document_id, entry) => {
                let chunks =
                    process_syntax_job(&entry.job, &mut syntax, &entry.cancel, &shared.stop);
                let mut state = lock_state(&shared.state);
                state.in_flight_syntax_document = None;
                state.in_flight_syntax_cancel = None;
                let wake = if let Some(chunks) = chunks
                    && !entry.cancel.load(Ordering::Acquire)
                    && !shared.stop.load(Ordering::Acquire)
                {
                    state.syntax_results.insert(document_id, chunks);
                    state.wake.clone()
                } else {
                    None
                };
                drop(state);
                wake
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
fn next_job(shared: &WorkerShared) -> Option<WorkItem> {
    let mut state = lock_state(&shared.state);
    loop {
        if shared.stop.load(Ordering::Acquire) || state.failed || state.failure.is_some() {
            return None;
        }
        let now = Instant::now();
        if let Some(work) = take_due_job(&mut state, now) {
            return Some(work);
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

/// Selects active work first, then MRU due work across the analysis and syntax queues.
fn take_due_job(state: &mut WorkerState, now: Instant) -> Option<WorkItem> {
    if let Some(active) = state.active_document
        && let Some(entry) = state.pending.get(&active)
        && entry.job.due_at.is_none_or(|due| due <= now)
    {
        let entry = state.pending.remove(&active)?;
        state.in_flight_document = Some(active);
        state.in_flight_cancel = Some(Arc::clone(&entry.cancellation.cancel));
        return Some(WorkItem::Analysis(active, entry));
    }
    if let Some(active) = state.active_document
        && state.pending_syntax.contains_key(&active)
    {
        let entry = state.pending_syntax.remove(&active)?;
        state.in_flight_syntax_document = Some(active);
        state.in_flight_syntax_cancel = Some(Arc::clone(&entry.cancel));
        return Some(WorkItem::Syntax(active, entry));
    }
    let due_analysis = state
        .pending
        .iter()
        .filter(|(_, entry)| entry.job.due_at.is_none_or(|due| due <= now))
        .max_by_key(|(_, entry)| entry.sequence)
        .map(|(document_id, _)| *document_id);
    let latest_syntax = state
        .pending_syntax
        .iter()
        .max_by_key(|(_, entry)| entry.sequence)
        .map(|(document_id, _)| *document_id);
    match (due_analysis, latest_syntax) {
        (Some(document_id), Some(syntax_document)) => {
            let analysis_sequence = state
                .pending
                .get(&document_id)
                .map_or(0, |entry| entry.sequence);
            let syntax_sequence = state
                .pending_syntax
                .get(&syntax_document)
                .map_or(0, |entry| entry.sequence);
            if syntax_sequence >= analysis_sequence {
                let entry = state.pending_syntax.remove(&syntax_document)?;
                state.in_flight_syntax_document = Some(syntax_document);
                state.in_flight_syntax_cancel = Some(Arc::clone(&entry.cancel));
                Some(WorkItem::Syntax(syntax_document, entry))
            } else {
                let entry = state.pending.remove(&document_id)?;
                state.in_flight_document = Some(document_id);
                state.in_flight_cancel = Some(Arc::clone(&entry.cancellation.cancel));
                Some(WorkItem::Analysis(document_id, entry))
            }
        }
        (Some(document_id), None) => {
            let entry = state.pending.remove(&document_id)?;
            state.in_flight_document = Some(document_id);
            state.in_flight_cancel = Some(Arc::clone(&entry.cancellation.cancel));
            Some(WorkItem::Analysis(document_id, entry))
        }
        (None, Some(document_id)) => {
            let entry = state.pending_syntax.remove(&document_id)?;
            state.in_flight_syntax_document = Some(document_id);
            state.in_flight_syntax_cancel = Some(Arc::clone(&entry.cancel));
            Some(WorkItem::Syntax(document_id, entry))
        }
        (None, None) => None,
    }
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
