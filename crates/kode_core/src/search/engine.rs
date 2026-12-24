// @author kongweiguang

//! Bounded search orchestration with detached, generation-safe subscriptions.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kode_buffer::{TextBuffer, search::SearchQuery as BufferSearchQuery};

use crate::workspace::{DirtyBufferSnapshot, WorkspaceFs};

use super::types::{
    CancelToken, MAX_RETAINED_SEARCH_BYTES, MAX_RETAINED_SEARCH_HITS, SearchBatch,
    SearchGeneration, SearchMode, SearchQuery,
};
use super::worker::{SearchMetrics, SearchRun, WorkerLimiter, run_generation};

const SEARCH_CHANNEL_CAPACITY: usize = 64;

/// Injectable recursive filesystem and dirty-buffer source for global search.
pub trait SearchSource: WorkspaceFs {
    /// Captures an immutable dirty editor snapshot instead of reading stale disk bytes.
    fn dirty_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        WorkspaceFs::dirty_buffer_snapshot(self, relative_path)
    }

    /// Returns whether one captured dirty revision is still current.
    fn dirty_revision_is_current(&self, relative_path: &str, revision: u64) -> bool {
        self.dirty_snapshot(relative_path)
            .is_some_and(|snapshot| snapshot.revision() == revision)
    }

    /// Runs a small publication step under the source's dirty-revision guard when available.
    ///
    /// Mutable overlay sources should override `WorkspaceFs::with_dirty_revision_current` to make
    /// the revision check and batch enqueue one guarded operation.
    fn publish_if_dirty_revision_current(
        &self,
        relative_path: &str,
        revision: u64,
        publish: &mut dyn FnMut(),
    ) -> bool {
        WorkspaceFs::with_dirty_revision_current(self, relative_path, revision, publish)
    }
}

impl<T: WorkspaceFs + ?Sized> SearchSource for T {}

/// Error encountered while validating or starting a search generation.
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
    /// A regular-expression pattern was rejected by the shared buffer kernel.
    InvalidPattern {
        /// Rejected pattern text.
        pattern: String,
    },
    /// The shared buffer kernel could not construct its validation buffer.
    KernelFailure,
}

impl std::fmt::Display for SearchError {
    /// Formats the search lifecycle failure.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GenerationExhausted => f.write_str("search generation counter is exhausted"),
            Self::LockPoisoned => f.write_str("search engine state lock is poisoned"),
            Self::ThreadSpawn(error) => write!(f, "search worker could not start: {error}"),
            Self::WorkerPanicked => f.write_str("search coordinator panicked"),
            Self::InvalidPattern { pattern } => {
                write!(f, "invalid regular-expression pattern: {pattern}")
            }
            Self::KernelFailure => f.write_str("shared search kernel could not be initialized"),
        }
    }
}

impl std::error::Error for SearchError {}

struct RunningSearch {
    cancel: CancelToken,
    _join: JoinHandle<()>,
}

#[derive(Default)]
struct EngineState {
    generation: u64,
    running: Vec<RunningSearch>,
}

/// Owns search generations, bounded scan permits, and hard retained-result budgets.
pub struct GlobalSearchEngine {
    source: Arc<dyn SearchSource>,
    worker_count: usize,
    retention_hits: usize,
    retention_bytes: usize,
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
            .field("retention_hits", &self.retention_hits)
            .field("retention_bytes", &self.retention_bytes)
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
    /// Creates an engine using the production hard hit and payload limits.
    #[must_use]
    pub fn new<S: SearchSource>(source: Arc<S>, worker_count: usize) -> Self {
        let source: Arc<dyn SearchSource> = source;
        Self::from_source(source, worker_count)
    }

    /// Creates an engine from a workspace-owned source, ready for UI controller assembly.
    #[must_use]
    pub fn from_source(source: Arc<dyn SearchSource>, worker_count: usize) -> Self {
        Self::build(
            source,
            worker_count,
            MAX_RETAINED_SEARCH_HITS,
            MAX_RETAINED_SEARCH_BYTES,
        )
    }

    /// Creates an engine with caller-selected ceilings that can never exceed production limits.
    #[must_use]
    pub fn with_retention_budget<S: SearchSource>(
        source: Arc<S>,
        worker_count: usize,
        max_hits: usize,
        max_bytes: usize,
    ) -> Self {
        let source: Arc<dyn SearchSource> = source;
        Self::build(source, worker_count, max_hits, max_bytes)
    }

    /// Builds a search engine while clamping every configured budget to the production ceilings.
    fn build(
        source: Arc<dyn SearchSource>,
        worker_count: usize,
        max_hits: usize,
        max_bytes: usize,
    ) -> Self {
        let available = thread::available_parallelism().map_or(4, |count| count.get());
        let worker_count = worker_count.max(1).min(available.min(32));
        Self {
            source,
            worker_count,
            retention_hits: max_hits.min(MAX_RETAINED_SEARCH_HITS),
            retention_bytes: max_bytes.min(MAX_RETAINED_SEARCH_BYTES),
            start_gate: Mutex::new(()),
            state: Mutex::new(EngineState::default()),
            current_generation: Arc::new(AtomicU64::new(0)),
            metrics: Arc::new(SearchMetrics::default()),
            limiter: Arc::new(WorkerLimiter::new(worker_count)),
        }
    }

    /// Starts a generation, cancels older work, and detaches without joining old workers.
    pub fn start_search(&self, query: SearchQuery) -> Result<SearchSubscription, SearchError> {
        validate_query(&query)?;
        let _gate = self
            .start_gate
            .lock()
            .map_err(|_| SearchError::LockPoisoned)?;
        let (generation, older) = {
            let mut state = self.state.lock().map_err(|_| SearchError::LockPoisoned)?;
            let next = state
                .generation
                .checked_add(1)
                .ok_or(SearchError::GenerationExhausted)?;
            state.generation = next;
            self.current_generation.store(next, Ordering::Release);
            (SearchGeneration(next), std::mem::take(&mut state.running))
        };
        cancel_and_detach(older);

        let token = CancelToken::new();
        let (sender, receiver) = mpsc::sync_channel(SEARCH_CHANNEL_CAPACITY);
        let run = SearchRun {
            source: Arc::clone(&self.source),
            query,
            generation,
            cancel: token.clone(),
            retention_hits: self.retention_hits,
            retention_bytes: self.retention_bytes,
            limiter: Arc::clone(&self.limiter),
            sender,
            metrics: Arc::clone(&self.metrics),
        };
        // Increment before spawn so wait_for_idle cannot miss an in-flight thread.
        self.metrics
            .spawned_not_finished
            .fetch_add(1, Ordering::AcqRel);
        let metrics = Arc::clone(&self.metrics);
        let join = match thread::Builder::new()
            .name(format!("kode-search-{}", generation.0))
            .spawn(move || {
                run_generation(run);
                // Decrement after the thread function returns for any exit path.
                if metrics.spawned_not_finished.fetch_sub(1, Ordering::AcqRel) == 1
                    && let Ok(_guard) = metrics.idle_lock.lock()
                {
                    metrics.idle_condvar.notify_all();
                }
            }) {
            Ok(join) => join,
            Err(error) => {
                self.metrics
                    .spawned_not_finished
                    .fetch_sub(1, Ordering::AcqRel);
                return Err(SearchError::ThreadSpawn(error));
            }
        };
        let mut state = self.state.lock().map_err(|_| SearchError::LockPoisoned)?;
        state.running.push(RunningSearch {
            cancel: token.clone(),
            _join: join,
        });
        Ok(SearchSubscription {
            generation,
            receiver,
            token,
            current_generation: Arc::clone(&self.current_generation),
            stale_dropped: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Cancels and detaches all generations, invalidating queued panel results immediately.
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
            std::mem::take(&mut state.running)
        };
        cancel_and_detach(running);
        Ok(())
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

    /// Blocks until all spawned search workers have returned, or `timeout` elapses.
    ///
    /// Returns `true` when every spawned thread has exited. This closes the race where
    /// a spawned thread has not yet entered its worker guard, making shutdown
    /// verification deterministic in tests.
    pub fn wait_for_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let Ok(mut guard) = self.metrics.idle_lock.lock() else {
            return false;
        };
        loop {
            if self.metrics.spawned_not_finished.load(Ordering::Acquire) == 0 {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (new_guard, wait_result) = self
                .metrics
                .idle_condvar
                .wait_timeout(guard, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard = new_guard;
            if wait_result.timed_out() {
                return self.metrics.spawned_not_finished.load(Ordering::Acquire) == 0;
            }
        }
    }
}

impl Drop for GlobalSearchEngine {
    /// Cancels workers and releases their handles without waiting for filesystem I/O.
    fn drop(&mut self) {
        let running = match self.state.get_mut() {
            Ok(state) => std::mem::take(&mut state.running),
            Err(poisoned) => std::mem::take(&mut poisoned.into_inner().running),
        };
        cancel_and_detach(running);
    }
}

/// Cancels and detaches coordinators so a slow reader cannot stall the caller.
fn cancel_and_detach(running: Vec<RunningSearch>) {
    for item in &running {
        item.cancel.cancel();
    }
    drop(running);
}

/// Validates regular expressions using the same kernel used for all production matching.
fn validate_query(query: &SearchQuery) -> Result<(), SearchError> {
    if query.mode() != SearchMode::Regex {
        return Ok(());
    }
    let buffer = TextBuffer::new("").map_err(|_| SearchError::KernelFailure)?;
    let kernel_query = BufferSearchQuery::Regex {
        pattern: query.pattern.clone(),
        case_sensitive: query.case_sensitive,
    };
    kernel_query
        .find_all(&buffer, buffer.revision(), &kode_buffer::CancelToken::new())
        .map(|_| ())
        .map_err(|_| SearchError::InvalidPattern {
            pattern: query.pattern.clone(),
        })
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
        let started_at = Instant::now();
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
            && batch.generation.0 == self.current_generation.load(Ordering::Acquire)
            && !self.token.is_cancelled()
    }
}

impl Drop for SearchSubscription {
    /// Cancels this generation if its receiver leaves scope.
    fn drop(&mut self) {
        self.token.cancel();
    }
}
