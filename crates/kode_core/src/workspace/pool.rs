// @author kongweiguang

//! Fixed-thread, bounded-queue worker pool shared by workspace directory expansions.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

/// Maximum number of workspace worker threads in one pool.
pub const MAX_WORKSPACE_POOL_THREADS: usize = 16;

/// Maximum queued jobs waiting for a workspace worker.
pub const MAX_PENDING_WORKSPACE_JOBS: usize = 256;

/// Boxed job type kept behind the pool's bounded queue.
type WorkspaceJob = Box<dyn FnOnce() + Send + 'static>;

/// Mutable queue state guarded by one mutex and condition variable.
struct PoolState {
    jobs: VecDeque<WorkspaceJob>,
    accepting: bool,
}

/// Shared queue and wakeup primitive used by all fixed workers.
struct PoolShared {
    state: Mutex<PoolState>,
    wake: Condvar,
}

/// Worker-pool construction, queue, and execution failures.
#[derive(Debug)]
#[non_exhaustive]
pub enum WorkspacePoolError {
    /// Zero workers would leave submitted jobs without any execution path.
    InvalidThreadCount,
    /// The requested count exceeds the fixed workspace ceiling.
    ThreadLimitExceeded,
    /// The bounded pending-job queue is full.
    QueueFull,
    /// The pool has begun shutdown and accepts no new work.
    Shutdown,
    /// The operating system refused a named worker thread.
    Spawn(io::Error),
}

impl fmt::Display for WorkspacePoolError {
    /// Formats a recoverable pool failure.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidThreadCount => {
                formatter.write_str("workspace pool needs at least one thread")
            }
            Self::ThreadLimitExceeded => {
                formatter.write_str("workspace pool thread limit exceeded")
            }
            Self::QueueFull => formatter.write_str("workspace pool queue is full"),
            Self::Shutdown => formatter.write_str("workspace pool is shutting down"),
            Self::Spawn(error) => write!(formatter, "workspace worker spawn failed: {error}"),
        }
    }
}

impl std::error::Error for WorkspacePoolError {
    /// Exposes the underlying thread-spawn failure.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(error) => Some(error),
            _ => None,
        }
    }
}

/// Fixed worker set with bounded pending work and deterministic shutdown.
pub struct WorkspacePool {
    shared: Arc<PoolShared>,
    workers: Vec<JoinHandle<()>>,
    thread_count: usize,
}

impl fmt::Debug for WorkspacePool {
    /// Summarizes pool bounds without formatting user jobs.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspacePool")
            .field("thread_count", &self.thread_count)
            .field("pending_len", &self.pending_len())
            .finish_non_exhaustive()
    }
}

impl WorkspacePool {
    /// Spawns exactly `thread_count` named workers or cleans up partial construction.
    pub fn new(thread_count: usize) -> Result<Self, WorkspacePoolError> {
        validate_thread_count(thread_count)?;
        let shared = Arc::new(PoolShared {
            state: Mutex::new(PoolState {
                jobs: VecDeque::with_capacity(MAX_PENDING_WORKSPACE_JOBS),
                accepting: true,
            }),
            wake: Condvar::new(),
        });
        let mut workers: Vec<JoinHandle<()>> = Vec::with_capacity(thread_count);
        for index in 0..thread_count {
            match spawn_worker(&shared, index) {
                Ok(worker) => workers.push(worker),
                Err(error) => {
                    stop_and_join(&shared, &mut workers);
                    return Err(WorkspacePoolError::Spawn(error));
                }
            }
        }
        Ok(Self {
            shared,
            workers,
            thread_count,
        })
    }

    /// Submits one job or returns a typed bound/shutdown error without blocking the UI.
    pub fn execute(&self, job: impl FnOnce() + Send + 'static) -> Result<(), WorkspacePoolError> {
        let mut state = lock(&self.shared.state);
        if !state.accepting {
            return Err(WorkspacePoolError::Shutdown);
        }
        if state.jobs.len() >= MAX_PENDING_WORKSPACE_JOBS {
            return Err(WorkspacePoolError::QueueFull);
        }
        state.jobs.push_back(Box::new(job));
        drop(state);
        self.shared.wake.notify_one();
        Ok(())
    }

    /// Returns the fixed worker count, not the number of currently busy threads.
    #[must_use]
    pub const fn thread_count(&self) -> usize {
        self.thread_count
    }

    /// Returns the current bounded queue length.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        lock(&self.shared.state).jobs.len()
    }
}

impl Drop for WorkspacePool {
    /// Cancels queued expansions, wakes every worker, and joins without self-deadlocking.
    fn drop(&mut self) {
        stop_and_join(&self.shared, &mut self.workers);
    }
}

/// Validates fixed pool bounds before allocating any thread or queue state.
fn validate_thread_count(thread_count: usize) -> Result<(), WorkspacePoolError> {
    if thread_count == 0 {
        Err(WorkspacePoolError::InvalidThreadCount)
    } else if thread_count > MAX_WORKSPACE_POOL_THREADS {
        Err(WorkspacePoolError::ThreadLimitExceeded)
    } else {
        Ok(())
    }
}

/// Spawns one profiler-attributable worker through the approved thread builder.
fn spawn_worker(shared: &Arc<PoolShared>, index: usize) -> io::Result<JoinHandle<()>> {
    let shared = Arc::clone(shared);
    std::thread::Builder::new()
        .name(format!("kode-workspace-{index}"))
        .spawn(move || worker_loop(shared))
}

/// Runs jobs until shutdown, waiting without holding the queue lock during user code.
fn worker_loop(shared: Arc<PoolShared>) {
    loop {
        let job = {
            let mut state = lock(&shared.state);
            loop {
                if let Some(job) = state.jobs.pop_front() {
                    break job;
                }
                if !state.accepting {
                    return;
                }
                state = shared
                    .wake
                    .wait(state)
                    .unwrap_or_else(|error| error.into_inner());
            }
        };
        job();
    }
}

/// Stops acceptance, cancels pending work, wakes workers, and joins other threads.
fn stop_and_join(shared: &PoolShared, workers: &mut Vec<JoinHandle<()>>) {
    {
        let mut state = lock(&shared.state);
        state.accepting = false;
        state.jobs.clear();
    }
    shared.wake.notify_all();
    let current = std::thread::current().id();
    for worker in workers.drain(..) {
        if worker.thread().id() != current {
            let _ = worker.join();
        }
    }
}

/// Recovers queue state after unrelated panics while keeping user code outside the lock.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_PENDING_WORKSPACE_JOBS, MAX_WORKSPACE_POOL_THREADS, WorkspacePool, WorkspacePoolError,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    /// Verifies fixed concurrency and completion of all accepted jobs.
    #[test]
    fn bounded_pool_executes_without_exceeding_thread_cap() {
        assert!(matches!(
            WorkspacePool::new(0),
            Err(WorkspacePoolError::InvalidThreadCount)
        ));
        assert!(matches!(
            WorkspacePool::new(MAX_WORKSPACE_POOL_THREADS + 1),
            Err(WorkspacePoolError::ThreadLimitExceeded)
        ));
        let pool = WorkspacePool::new(2).unwrap_or_else(|error| panic!("pool: {error}"));
        let active = Arc::new(AtomicUsize::new(0));
        let maximum = Arc::new(AtomicUsize::new(0));
        let completed = Arc::new(AtomicUsize::new(0));
        for _ in 0..32 {
            let active = Arc::clone(&active);
            let maximum = Arc::clone(&maximum);
            let completed = Arc::clone(&completed);
            pool.execute(move || {
                let current = active.fetch_add(1, Ordering::AcqRel) + 1;
                maximum.fetch_max(current, Ordering::AcqRel);
                std::thread::sleep(Duration::from_millis(1));
                active.fetch_sub(1, Ordering::AcqRel);
                completed.fetch_add(1, Ordering::AcqRel);
            })
            .unwrap_or_else(|error| panic!("execute: {error}"));
        }
        wait_for_completion(&completed, 32);
        assert!(maximum.load(Ordering::Acquire) <= 2);
        assert_eq!(pool.thread_count(), 2);
    }

    /// Proves the pending queue rejects work above its hard bound instead of growing forever.
    #[test]
    fn pending_queue_has_a_hard_bound() {
        let pool = WorkspacePool::new(1).unwrap_or_else(|error| panic!("pool: {error}"));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        pool.execute(move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        })
        .unwrap_or_else(|error| panic!("execute: {error}"));
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_else(|error| panic!("worker did not start: {error}"));
        for _ in 0..MAX_PENDING_WORKSPACE_JOBS {
            pool.execute(|| {})
                .unwrap_or_else(|error| panic!("fill queue: {error}"));
        }
        assert!(matches!(
            pool.execute(|| {}),
            Err(WorkspacePoolError::QueueFull)
        ));
        let _ = release_tx.send(());
    }

    /// Waits with a deadline so a broken worker cannot hang the test suite forever.
    fn wait_for_completion(completed: &AtomicUsize, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while completed.load(Ordering::Acquire) < expected && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(completed.load(Ordering::Acquire), expected);
    }
}
