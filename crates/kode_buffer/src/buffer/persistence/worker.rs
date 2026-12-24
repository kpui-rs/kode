// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded byte-accounted asynchronous recovery work with explicit backpressure.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::DocumentRevision;

mod reservation;
mod runtime;
mod wal;

pub(crate) use self::wal::{WalOperationId, WalTask, recovery_transaction_bytes};

/// Hard recovery queue budget: exactly 4 MiB of acknowledged task payload bytes.
pub const RECOVERY_QUEUE_BUDGET_BYTES: usize = 4 * 1024 * 1024;
/// Compatibility alias for the recovery queue budget.
pub const MAX_RECOVERY_QUEUE_BYTES: usize = RECOVERY_QUEUE_BUDGET_BYTES;
const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// One unit of recovery work. Bytes are reserved before the task becomes visible
/// to the worker and are released only after successful durable completion.
pub trait RecoveryTask: Send + 'static {
    /// Returns the exact queue budget charged by this task.
    fn reserved_bytes(&self) -> usize;

    /// Performs durable work. Errors leave the task queued for explicit retry.
    fn run(&self) -> io::Result<()>;

    /// Returns the revision that becomes durable after `run` succeeds.
    fn completed_revision(&self) -> Option<DocumentRevision> {
        None
    }
}

/// Typed admission, degradation, and shutdown failures.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecoveryQueueError {
    /// The task cannot fit without exceeding the 4 MiB budget.
    QueueFull {
        /// Bytes requested by the rejected task.
        requested: usize,
        /// Total byte budget.
        budget: usize,
    },
    /// A prior durable operation failed; accepted work remains queued.
    CheckpointDegraded,
    /// The worker has started shutdown and accepts no new tasks.
    Shutdown,
    /// The requested wait exceeded its deadline; queued work was not dropped.
    Timeout,
    /// The worker mutex was poisoned by an external panic.
    Poisoned,
    /// The worker thread could not be started.
    Spawn(String),
}

impl fmt::Display for RecoveryQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueFull { requested, budget } => {
                write!(
                    formatter,
                    "recovery queue full: {requested} bytes exceeds {budget} budget"
                )
            }
            Self::CheckpointDegraded => formatter.write_str("recovery checkpoint is degraded"),
            Self::Shutdown => formatter.write_str("recovery worker is shutting down"),
            Self::Timeout => formatter.write_str("recovery worker wait timed out"),
            Self::Poisoned => formatter.write_str("recovery worker state is poisoned"),
            Self::Spawn(message) => write!(formatter, "recovery worker spawn failed: {message}"),
        }
    }
}

impl std::error::Error for RecoveryQueueError {}

/// Immutable worker counters for diagnostics and admission tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryWorkerStatus {
    queued_bytes: usize,
    durable_revision: DocumentRevision,
    degraded: bool,
    accepting: bool,
    finished: bool,
}

impl RecoveryWorkerStatus {
    #[must_use]
    /// Returns bytes currently reserved by queued or executing work.
    pub const fn queued_bytes(&self) -> usize {
        self.queued_bytes
    }
    #[must_use]
    /// Returns the newest successfully durable task revision.
    pub const fn durable_revision(&self) -> DocumentRevision {
        self.durable_revision
    }
    #[must_use]
    /// Returns whether a durable operation needs explicit retry.
    pub const fn checkpoint_degraded(&self) -> bool {
        self.degraded
    }
    #[must_use]
    /// Returns whether new tasks are still accepted.
    pub const fn is_accepting(&self) -> bool {
        self.accepting
    }
    #[must_use]
    /// Returns whether the worker thread has exited.
    pub const fn is_finished(&self) -> bool {
        self.finished
    }
}

struct State {
    queue: VecDeque<Box<dyn RecoveryTask>>,
    queued_bytes: usize,
    reservations: usize,
    active: bool,
    accepting: bool,
    shutdown: bool,
    finished: bool,
    degraded: bool,
    retry_requested: bool,
}

impl State {
    fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            queued_bytes: 0,
            reservations: 0,
            active: false,
            accepting: true,
            shutdown: false,
            finished: false,
            degraded: false,
            retry_requested: false,
        }
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    durable: AtomicU64,
    degraded: AtomicBool,
    budget: usize,
}

/// A named worker thread and its bounded durable queue.
///
/// Cloning is intentionally unsupported; use `Arc<RecoveryWorker>` when a save
/// session needs to share the owner’s queue.
pub struct RecoveryWorker {
    shared: Arc<Shared>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for RecoveryWorker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecoveryWorker")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl RecoveryWorker {
    /// Starts a worker with the mandatory 4 MiB budget.
    #[must_use]
    pub fn new() -> Self {
        Self::with_budget(RECOVERY_QUEUE_BUDGET_BYTES)
    }

    /// Starts a worker with an explicit budget for deterministic boundary tests.
    #[must_use]
    pub fn with_budget(budget: usize) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new()),
            changed: Condvar::new(),
            durable: AtomicU64::new(0),
            degraded: AtomicBool::new(false),
            budget,
        });
        let thread_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("kode-recovery-worker".to_string())
            .spawn(move || runtime::worker_main(thread_shared));
        let (handle, spawn_error) = match handle {
            Ok(handle) => (Some(handle), None),
            Err(error) => (None, Some(error.to_string())),
        };
        if let Some(message) = spawn_error {
            shared.degraded.store(true, Ordering::Release);
            if let Ok(mut state) = shared.state.lock() {
                state.accepting = false;
                state.finished = true;
                state.degraded = true;
                state.retry_requested = false;
                // Keep the reason in the thread name-independent diagnostic status.
                let _ = message;
            }
        }
        Self {
            shared,
            handle: Mutex::new(handle),
        }
    }

    /// Reserves and enqueues one task, or returns typed backpressure.
    pub fn push<T>(&self, task: T) -> Result<(), RecoveryQueueError>
    where
        T: RecoveryTask,
    {
        self.push_boxed(Box::new(task))
    }

    /// Alias for `push` emphasizing that admission never waits for disk I/O.
    pub fn try_enqueue<T>(&self, task: T) -> Result<(), RecoveryQueueError>
    where
        T: RecoveryTask,
    {
        self.push(task)
    }

    /// Boxed variant used by the buffer’s type-erased WAL task adapter.
    pub(crate) fn push_boxed(&self, task: Box<dyn RecoveryTask>) -> Result<(), RecoveryQueueError> {
        let requested = task.reserved_bytes();
        let mut state = self.lock_state()?;
        let available = self.shared.budget.saturating_sub(state.queued_bytes);
        if requested > available || requested > self.shared.budget {
            return Err(RecoveryQueueError::QueueFull {
                requested,
                budget: self.shared.budget,
            });
        }
        if !state.accepting || state.shutdown {
            return Err(RecoveryQueueError::Shutdown);
        }
        if state.degraded {
            return Err(RecoveryQueueError::CheckpointDegraded);
        }
        state.queued_bytes =
            state
                .queued_bytes
                .checked_add(requested)
                .ok_or(RecoveryQueueError::QueueFull {
                    requested,
                    budget: self.shared.budget,
                })?;
        state.queue.push_back(task);
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Waits for all currently queued work using a bounded default deadline.
    pub fn flush(&self) -> Result<(), RecoveryQueueError> {
        self.flush_timeout(Duration::from_secs(5))
    }

    /// Waits for the queue to drain without discarding work on timeout.
    pub fn flush_timeout(&self, timeout: Duration) -> Result<(), RecoveryQueueError> {
        let deadline = Instant::now() + timeout;
        let mut state = self.lock_state()?;
        while state.active || !state.queue.is_empty() || state.reservations > 0 {
            if state.degraded && !state.retry_requested && !state.active {
                return Err(RecoveryQueueError::CheckpointDegraded);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(RecoveryQueueError::Timeout);
            }
            let (next, wait) = self
                .shared
                .changed
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .map_err(|_| RecoveryQueueError::Poisoned)?;
            state = next;
            if wait.timed_out()
                && (state.active || !state.queue.is_empty() || state.reservations > 0)
            {
                return Err(RecoveryQueueError::Timeout);
            }
        }
        if state.degraded && !state.retry_requested && !state.active {
            Err(RecoveryQueueError::CheckpointDegraded)
        } else {
            Ok(())
        }
    }

    /// Waits until `revision` is durable, preserving the revision ordering contract.
    pub fn flush_through(
        &self,
        revision: DocumentRevision,
        timeout: Duration,
    ) -> Result<(), RecoveryQueueError> {
        if revision.raw() <= self.durable_revision().raw() {
            return Ok(());
        }
        let deadline = Instant::now() + timeout;
        let mut state = self.lock_state()?;
        while self.durable_revision().raw() < revision.raw() {
            if state.degraded && !state.retry_requested && !state.active {
                return Err(RecoveryQueueError::CheckpointDegraded);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(RecoveryQueueError::Timeout);
            }
            let (next, wait) = self
                .shared
                .changed
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .map_err(|_| RecoveryQueueError::Poisoned)?;
            state = next;
            if wait.timed_out() && self.durable_revision().raw() < revision.raw() {
                return Err(RecoveryQueueError::Timeout);
            }
        }
        Ok(())
    }

    /// Retries the retained head task after an explicit storage recovery action.
    pub fn retry(&self) -> Result<(), RecoveryQueueError> {
        let mut state = self.lock_state()?;
        if state.shutdown {
            return Err(RecoveryQueueError::Shutdown);
        }
        state.retry_requested = true;
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Returns the newest revision whose task completed successfully.
    #[must_use]
    pub fn durable_revision(&self) -> DocumentRevision {
        DocumentRevision::new(self.shared.durable.load(Ordering::Acquire))
    }

    /// Seeds the acknowledgement watermark when opening an already recovered stream.
    pub(crate) fn seed_durable(&self, revision: DocumentRevision) {
        let _ = self
            .shared
            .durable
            .fetch_max(revision.raw(), Ordering::AcqRel);
    }

    /// Returns whether any checkpoint operation is awaiting explicit retry.
    #[must_use]
    pub fn checkpoint_degraded(&self) -> bool {
        self.shared.degraded.load(Ordering::Acquire)
    }

    /// Returns whether this worker is still accepting new recovery tasks.
    #[must_use]
    pub(crate) fn is_accepting(&self) -> bool {
        self.shared
            .state
            .lock()
            .is_ok_and(|state| state.accepting && !state.shutdown)
    }

    /// Returns a consistent diagnostic snapshot.
    #[must_use]
    pub fn status(&self) -> RecoveryWorkerStatus {
        match self.shared.state.lock() {
            Ok(state) => RecoveryWorkerStatus {
                queued_bytes: state.queued_bytes,
                durable_revision: self.durable_revision(),
                degraded: state.degraded,
                accepting: state.accepting,
                finished: state.finished,
            },
            Err(_) => RecoveryWorkerStatus {
                queued_bytes: 0,
                durable_revision: self.durable_revision(),
                degraded: true,
                accepting: false,
                finished: true,
            },
        }
    }

    /// Stops admission, drains pending work up to `timeout`, and joins if exited.
    pub fn shutdown(&self, timeout: Duration) -> Result<(), RecoveryQueueError> {
        let deadline = Instant::now() + timeout;
        let mut state = self.lock_state()?;
        state.accepting = false;
        state.shutdown = true;
        state.retry_requested = true;
        self.shared.changed.notify_all();
        while !state.finished || state.reservations > 0 {
            let now = Instant::now();
            if now >= deadline {
                return Err(RecoveryQueueError::Timeout);
            }
            let (next, wait) = self
                .shared
                .changed
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .map_err(|_| RecoveryQueueError::Poisoned)?;
            state = next;
            if wait.timed_out() && !state.finished {
                return Err(RecoveryQueueError::Timeout);
            }
        }
        drop(state);
        if let Ok(mut handle) = self.handle.lock()
            && let Some(thread) = handle.take()
        {
            let _ = thread.join();
        }
        if self.checkpoint_degraded() {
            Err(RecoveryQueueError::CheckpointDegraded)
        } else {
            Ok(())
        }
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, State>, RecoveryQueueError> {
        self.shared
            .state
            .lock()
            .map_err(|_| RecoveryQueueError::Poisoned)
    }
}

impl Default for RecoveryWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for RecoveryWorker {
    fn drop(&mut self) {
        let _ = self.shutdown(DEFAULT_SHUTDOWN_TIMEOUT);
        if let Ok(handle) = self.handle.get_mut() {
            // Dropping a JoinHandle detaches a timed-out thread; its Arc keeps state alive.
            handle.take();
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
