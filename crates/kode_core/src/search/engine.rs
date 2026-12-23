// @author kongweiguang

//! Bounded cancellable search orchestration and generation-safe subscriptions.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::workspace::WorkspaceFs;

use super::types::{CancelToken, SearchBatch, SearchGeneration, SearchQuery};
use super::worker::{SearchMetrics, SearchRun, WorkerLimiter, run_generation};

const SEARCH_CHANNEL_CAPACITY: usize = 64;

/// Injectable recursive filesystem source for deterministic global-search runs.
pub trait SearchSource: WorkspaceFs {}

impl<T: WorkspaceFs> SearchSource for T {}

/// Error encountered while starting or stopping a search generation.
#[derive(Debug)]
pub enum SearchError {
    /// Search generations reached the end of the non-wrapping 64-bit domain.
    GenerationExhausted,
    /// Engine state was poisoned by a panicking caller.
    LockPoisoned,
    /// A worker thread could not be started.
    ThreadSpawn(io::Error),
    /// A search coordinator panicked before it could be joined.
    WorkerPanicked,
}

impl std::fmt::Display for SearchError {
    /// Formats the search lifecycle failure.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GenerationExhausted => f.write_str("search generation counter is exhausted"),
            Self::LockPoisoned => f.write_str("search engine state lock is poisoned"),
            Self::ThreadSpawn(error) => write!(f, "search worker could not start: {error}"),
            Self::WorkerPanicked => f.write_str("search coordinator panicked"),
        }
    }
}

impl std::error::Error for SearchError {}

struct RunningSearch {
    cancel: CancelToken,
    join: JoinHandle<()>,
}

#[derive(Default)]
struct EngineState {
    generation: u64,
    running: Vec<RunningSearch>,
}

/// Owns search generations, bounded scan permits, and clean worker shutdown.
pub struct GlobalSearchEngine {
    source: Arc<dyn SearchSource>,
    worker_count: usize,
    start_gate: Mutex<()>,
    state: Mutex<EngineState>,
    current_generation: Arc<AtomicU64>,
    metrics: Arc<SearchMetrics>,
    limiter: Arc<WorkerLimiter>,
}

impl std::fmt::Debug for GlobalSearchEngine {
    /// Reports lifecycle counters without exposing the injected filesystem source.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlobalSearchEngine")
            .field("worker_count", &self.worker_count)
            .field(
                "generation",
                &self.current_generation.load(Ordering::Relaxed),
            )
            .field("workers_started", &self.workers_started())
            .field("workers_finished", &self.workers_finished())
            .finish_non_exhaustive()
    }
}

impl GlobalSearchEngine {
    /// Creates an engine using bounded scan permits and an injectable workspace source.
    #[must_use]
    pub fn new<S: SearchSource>(source: Arc<S>, worker_count: usize) -> Self {
        let source: Arc<dyn SearchSource> = source;
        let available = thread::available_parallelism().map_or(4, |count| count.get());
        let worker_count = worker_count.max(1).min(available.min(32));
        Self {
            source,
            worker_count,
            start_gate: Mutex::new(()),
            state: Mutex::new(EngineState::default()),
            current_generation: Arc::new(AtomicU64::new(0)),
            metrics: Arc::new(SearchMetrics::default()),
            limiter: Arc::new(WorkerLimiter::new(worker_count)),
        }
    }

    /// Starts a generation and requests cancellation of every older coordinator without waiting for I/O.
    pub fn start_search(&self, query: SearchQuery) -> Result<SearchSubscription, SearchError> {
        let _gate = self
            .start_gate
            .lock()
            .map_err(|_| SearchError::LockPoisoned)?;
        let generation = {
            let mut state = self.state.lock().map_err(|_| SearchError::LockPoisoned)?;
            let next = state
                .generation
                .checked_add(1)
                .ok_or(SearchError::GenerationExhausted)?;
            state.generation = next;
            self.current_generation.store(next, Ordering::Release);
            for running in &state.running {
                running.cancel.cancel();
            }
            SearchGeneration(next)
        };
        self.reap_finished()?;
        let token = CancelToken::new();
        let (sender, receiver) = mpsc::sync_channel(SEARCH_CHANNEL_CAPACITY);
        let run = SearchRun {
            source: Arc::clone(&self.source),
            query,
            generation,
            cancel: token.clone(),
            worker_count: self.worker_count,
            limiter: Arc::clone(&self.limiter),
            sender,
            metrics: Arc::clone(&self.metrics),
        };
        let join = thread::Builder::new()
            .name(format!("kode-search-{}", generation.0))
            .spawn(move || run_generation(run))
            .map_err(SearchError::ThreadSpawn)?;
        let mut state = self.state.lock().map_err(|_| SearchError::LockPoisoned)?;
        state.running.push(RunningSearch {
            cancel: token.clone(),
            join,
        });
        Ok(SearchSubscription {
            generation,
            receiver,
            token,
            current_generation: Arc::clone(&self.current_generation),
            stale_dropped: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Cancels and joins all search generations, invalidating queued panel results.
    pub fn cancel_active(&self) -> Result<(), SearchError> {
        let _gate = self
            .start_gate
            .lock()
            .map_err(|_| SearchError::LockPoisoned)?;
        let running = {
            let mut state = self.state.lock().map_err(|_| SearchError::LockPoisoned)?;
            if let Some(next) = state.generation.checked_add(1) {
                state.generation = next;
                self.current_generation.store(next, Ordering::Release);
            }
            let running = std::mem::take(&mut state.running);
            for item in &running {
                item.cancel.cancel();
            }
            running
        };
        join_all(running)
    }

    /// Cancels the active generation when a search panel closes.
    pub fn close_panel(&self) -> Result<(), SearchError> {
        self.cancel_active()
    }

    /// Returns the current generation used for unconditional stale-result rejection.
    #[must_use]
    pub fn current_generation(&self) -> SearchGeneration {
        SearchGeneration(self.current_generation.load(Ordering::Acquire))
    }

    /// Returns the number of search workers that entered their scan loops.
    #[must_use]
    pub fn workers_started(&self) -> usize {
        self.metrics.workers_started.load(Ordering::Acquire)
    }

    /// Returns the number of search workers that exited their scan loops.
    #[must_use]
    pub fn workers_finished(&self) -> usize {
        self.metrics.workers_finished.load(Ordering::Acquire)
    }

    /// Returns how many search workers are currently scanning.
    #[must_use]
    pub fn active_workers(&self) -> usize {
        self.metrics.active_workers.load(Ordering::Acquire)
    }

    /// Returns how many sends encountered a full bounded channel.
    #[must_use]
    pub fn backpressure_events(&self) -> usize {
        self.metrics.backpressure_events.load(Ordering::Acquire)
    }

    /// Joins completed coordinators without blocking on a still-running filesystem operation.
    fn reap_finished(&self) -> Result<(), SearchError> {
        let finished = {
            let mut state = self.state.lock().map_err(|_| SearchError::LockPoisoned)?;
            let mut finished = Vec::new();
            let mut running = Vec::with_capacity(state.running.len());
            for item in std::mem::take(&mut state.running) {
                if item.join.is_finished() {
                    finished.push(item);
                } else {
                    running.push(item);
                }
            }
            state.running = running;
            finished
        };
        join_all(finished)
    }
}

impl Drop for GlobalSearchEngine {
    /// Cancels and joins every retained generation before releasing source state.
    fn drop(&mut self) {
        let running = self
            .state
            .get_mut()
            .ok()
            .map(|state| std::mem::take(&mut state.running))
            .unwrap_or_default();
        for item in &running {
            item.cancel.cancel();
        }
        let _ = join_all(running);
    }
}

/// Joins a set of already-cancelled or completed coordinators.
fn join_all(running: Vec<RunningSearch>) -> Result<(), SearchError> {
    let mut panicked = false;
    for item in running {
        panicked |= item.join.join().is_err();
    }
    if panicked {
        Err(SearchError::WorkerPanicked)
    } else {
        Ok(())
    }
}

/// Receiver that drops every batch older than the engine's latest generation.
pub struct SearchSubscription {
    generation: SearchGeneration,
    receiver: Receiver<SearchBatch>,
    token: CancelToken,
    current_generation: Arc<AtomicU64>,
    stale_dropped: Arc<AtomicU64>,
}

impl std::fmt::Debug for SearchSubscription {
    /// Summarizes subscription generation and stale-drop count.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchSubscription")
            .field("generation", &self.generation)
            .field("stale_dropped", &self.stale_dropped())
            .finish_non_exhaustive()
    }
}

impl SearchSubscription {
    /// Returns this receiver's generation.
    #[must_use]
    pub const fn generation(&self) -> SearchGeneration {
        self.generation
    }

    /// Returns the number of queued stale or cancelled batches discarded by this receiver.
    #[must_use]
    pub fn stale_dropped(&self) -> u64 {
        self.stale_dropped.load(Ordering::Relaxed)
    }

    /// Requests cancellation without waiting for the worker coordinator to exit.
    pub fn cancel(&self) {
        self.token.cancel();
    }

    /// Receives the next non-stale batch, returning `None` when no batch is ready.
    pub fn try_recv(&self) -> Result<Option<SearchBatch>, TryRecvError> {
        loop {
            let batch = match self.receiver.try_recv() {
                Ok(batch) => batch,
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => return Err(TryRecvError::Disconnected),
            };
            if self.is_current(&batch) {
                return Ok(Some(batch));
            }
            self.stale_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Receives a non-stale batch within a timeout, or returns `None` when the timeout expires.
    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Option<SearchBatch>, mpsc::RecvTimeoutError> {
        let started_at = std::time::Instant::now();
        loop {
            let remaining = timeout.saturating_sub(started_at.elapsed());
            let batch = match self.receiver.recv_timeout(remaining) {
                Ok(batch) => batch,
                Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(mpsc::RecvTimeoutError::Disconnected);
                }
            };
            if self.is_current(&batch) {
                return Ok(Some(batch));
            }
            self.stale_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Drops cancelled work and every batch older than the engine's current generation.
    fn is_current(&self, batch: &SearchBatch) -> bool {
        batch.generation == self.generation
            && batch.generation >= SearchGeneration(self.current_generation.load(Ordering::Acquire))
            && !self.token.is_cancelled()
    }
}

impl Drop for SearchSubscription {
    /// Cancels this generation if its receiver leaves scope.
    fn drop(&mut self) {
        self.token.cancel();
    }
}
