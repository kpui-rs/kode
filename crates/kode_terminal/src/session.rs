// @author kongweiguang

//! Bounded terminal session API with explicit write credit and worker supervision.

mod credit;
mod send;
mod worker;

#[cfg(test)]
mod tests_lifecycle;
#[cfg(test)]
mod tests;

use crate::{GridDelta, PtyTransport};
use credit::{CreditLedger, lock_recover};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use worker::{ForegroundProbe, TransportSpec, WorkerCommand, WorkerSender, worker_inbox};

pub use credit::{CancellationToken, WRITE_CREDIT_BYTES, WriteReport};

/// Internal worker notifications used by the decoupled session manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalSessionEvent {
    /// A new immutable delta is available in the session mailbox.
    DeltaPublished,
    /// The worker published a new supervised lifecycle state.
    StateChanged(TerminalSessionState),
}

/// Type-erased internal listener; the callback never owns the session or manager.
pub(crate) type TerminalEventHook = Arc<dyn Fn(TerminalSessionEvent) + Send + Sync>;

const COMMAND_CAPACITY: usize = 64;

/// Bounded command accepted by a terminal session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalCommand {
    /// Sends one bounded chunk to the selected terminal transport.
    WriteBytes(Vec<u8>),
    /// Changes the grid and native pseudo-console dimensions.
    Resize { cols: u16, rows: u16 },
    /// Requests a complete immutable screen snapshot.
    RequestFullSync,
    /// Stops the worker and reaps its child process.
    Shutdown,
}

/// Observable worker lifecycle state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TerminalSessionState {
    /// Worker and transport are active.
    Running = 0,
    /// The session shut down or its helper reported a normal exit.
    Exited = 1,
    /// The transport failed or its helper ended without a valid exit frame.
    Faulted = 2,
}

pub(super) struct PublishedState {
    pub(super) latest: Mutex<Option<GridDelta>>,
    pub(super) ready: Condvar,
    pub(super) running: AtomicBool,
    pub(super) wake_pending: AtomicBool,
    pub(super) worker_wake_count: AtomicU64,
    pub(super) status: AtomicU8,
    pub(super) notification_count: AtomicU64,
    events: Mutex<Option<TerminalEventHook>>,
}

impl core::fmt::Debug for PublishedState {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("PublishedState")
            .field("running", &self.running.load(Ordering::Acquire))
            .field("status", &self.status.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl PublishedState {
    /// Reports whether an internal session-manager event hook is currently installed.
    pub(crate) fn has_event_hook(&self) -> bool {
        lock_recover(&self.events).is_some()
    }

    /// Emits after releasing mailbox locks so listeners can safely call back into the manager.
    pub(crate) fn emit(&self, event: TerminalSessionEvent) {
        let hook = lock_recover(&self.events).clone();
        if let Some(hook) = hook {
            hook(event);
        }
    }

    /// Publishes only real status edges, including faults raised before teardown starts.
    pub(crate) fn transition(&self, state: TerminalSessionState) {
        let previous = self.status.swap(state as u8, Ordering::AcqRel);
        if previous != state as u8 {
            self.emit(TerminalSessionEvent::StateChanged(state));
        }
    }
}

struct SessionInner {
    sender: WorkerSender,
    published: Arc<PublishedState>,
    credit: Arc<CreditLedger>,
    foreground_probe: Option<ForegroundProbe>,
    join: Mutex<Option<JoinHandle<io::Result<()>>>>,
    shutdown_error: Mutex<Option<(io::ErrorKind, String)>>,
    paste_lock: Mutex<()>,
    next_sequence: AtomicU64,
    stopped: AtomicBool,
}

impl SessionInner {
    /// Stops the worker once and preserves its cleanup error for every clone and later caller.
    fn stop(&self) -> io::Result<()> {
        if !self.stopped.swap(true, Ordering::AcqRel) {
            self.published.running.store(false, Ordering::Release);
            self.credit.stop();
            let _ = self.sender.try_send(WorkerCommand::Shutdown);
            self.published.ready.notify_all();
        }
        let mut join = lock_recover(&self.join);
        if let Some((kind, message)) = lock_recover(&self.shutdown_error).clone() {
            return Err(io::Error::new(kind, message));
        }
        let result = if let Some(worker) = join.take() {
            match worker.join() {
                Ok(result) => result,
                Err(_) => Err(io::Error::other("terminal worker panicked")),
            }
        } else {
            Ok(())
        };
        if let Err(error) = &result {
            *lock_recover(&self.shutdown_error) = Some((error.kind(), error.to_string()));
        }
        result
    }
}

impl Drop for SessionInner {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Cloneable handle to one dedicated terminal worker and its latest immutable frame.
#[derive(Clone)]
pub struct TerminalSession {
    inner: Arc<SessionInner>,
}

impl core::fmt::Debug for TerminalSession {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("TerminalSession")
            .field("state", &self.state())
            .field("in_flight_write_bytes", &self.inner.credit.in_flight())
            .finish()
    }
}

impl TerminalSession {
    /// Starts the deterministic in-memory loopback transport used by unit tests.
    #[must_use]
    pub fn loopback_for_tests(cols: u16, rows: u16, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        match Self::start(cols, rows, TransportSpec::Loopback, wake) {
            Ok(session) => session,
            Err(_) => Self::fallback_stopped(),
        }
    }

    /// Starts the deterministic loopback transport kept for source compatibility.
    #[must_use]
    pub fn new(cols: u16, rows: u16, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::loopback_for_tests(cols, rows, wake)
    }

    /// Starts a native PTY session on Windows or Unix and waits for child creation to finish.
    pub fn spawn_pty(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::spawn_pty_in(command, cols, rows, None, wake)
    }

    /// Starts a native PTY session in an optional working directory and waits for child creation.
    pub fn spawn_pty_in(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        working_dir: Option<PathBuf>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        crate::pty_unix::validate_dimensions(cols, rows)
            .map_err(crate::UnixPtyError::into_io_error)?;
        Self::start(
            cols,
            rows,
            TransportSpec::Pty {
                command: command.into(),
                working_dir,
            },
            wake,
        )
    }

    /// Starts a Windows ConPTY session and waits for child creation to finish.
    pub fn spawn_conpty(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::spawn_conpty_in(command, cols, rows, None, wake)
    }

    /// Starts a Windows ConPTY session in an optional working directory and waits for child creation.
    pub fn spawn_conpty_in(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        working_dir: Option<PathBuf>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::spawn_conpty_in_with_env(command, cols, rows, working_dir, Vec::new(), wake)
    }

    /// Starts a Windows ConPTY session with optional working directory and environment overrides.
    pub fn spawn_conpty_in_with_env(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        working_dir: Option<PathBuf>,
        env: Vec<(String, String)>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start(
            cols,
            rows,
            TransportSpec::ConPty {
                command: command.into(),
                working_dir,
                env,
            },
            wake,
        )
    }

    /// Starts a single-binary helper session and waits for helper startup.
    pub fn spawn_helper_session(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::spawn_helper_session_in(command, cols, rows, None, wake)
    }

    /// Starts a single-binary helper session in an optional working directory and waits for startup.
    pub fn spawn_helper_session_in(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        working_dir: Option<PathBuf>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start(
            cols,
            rows,
            TransportSpec::Helper {
                command: command.into(),
                working_dir,
            },
            wake,
        )
    }

    /// Starts a session around an injected transport for deterministic loopback and mock tests.
    pub fn spawn_with_transport(
        cols: u16,
        rows: u16,
        transport: Box<dyn PtyTransport>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start(cols, rows, TransportSpec::InjectedPty(transport), wake)
    }

    fn start(
        cols: u16,
        rows: u16,
        transport: TransportSpec,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let (sender, inbox) = worker_inbox(COMMAND_CAPACITY);
        let published = Arc::new(PublishedState {
            latest: Mutex::new(None),
            ready: Condvar::new(),
            running: AtomicBool::new(true),
            wake_pending: AtomicBool::new(false),
            worker_wake_count: AtomicU64::new(0),
            status: AtomicU8::new(TerminalSessionState::Running as u8),
            notification_count: AtomicU64::new(0),
            events: Mutex::new(None),
        });
        let credit = Arc::new(CreditLedger::new());
        let worker_state = Arc::clone(&published);
        let worker_credit = Arc::clone(&credit);
        let (ready_sender, ready_receiver) = sync_channel(1);
        let worker = worker::spawn_worker(worker::WorkerStart {
            inbox,
            published: worker_state,
            credit: worker_credit,
            wake,
            cols,
            rows,
            transport,
            ready: ready_sender,
        })?;
        match ready_receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(foreground_probe)) => Ok(Self {
                inner: Arc::new(SessionInner {
                    sender,
                    published,
                    credit,
                    foreground_probe,
                    join: Mutex::new(Some(worker)),
                    shutdown_error: Mutex::new(None),
                    paste_lock: Mutex::new(()),
                    next_sequence: AtomicU64::new(1),
                    stopped: AtomicBool::new(false),
                }),
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                let _ = sender.try_send(WorkerCommand::Shutdown);
                let _ = worker.join();
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("terminal worker startup failed: {error}"),
                ))
            }
        }
    }

    fn fallback_stopped() -> Self {
        let (sender, _) = worker_inbox(1);
        let credit = Arc::new(CreditLedger::new());
        credit.stop();
        Self {
            inner: Arc::new(SessionInner {
                sender,
                published: Arc::new(PublishedState {
                    latest: Mutex::new(None),
                    ready: Condvar::new(),
                    running: AtomicBool::new(false),
                    wake_pending: AtomicBool::new(false),
                    worker_wake_count: AtomicU64::new(0),
                    status: AtomicU8::new(TerminalSessionState::Exited as u8),
                    notification_count: AtomicU64::new(0),
                    events: Mutex::new(None),
                }),
                credit,
                foreground_probe: None,
                join: Mutex::new(None),
                shutdown_error: Mutex::new(None),
                paste_lock: Mutex::new(()),
                next_sequence: AtomicU64::new(1),
                stopped: AtomicBool::new(true),
            }),
        }
    }

    /// Attaches an internal listener without changing the legacy wake callback.
    pub(crate) fn set_event_hook(&self, hook: TerminalEventHook) {
        *lock_recover(&self.inner.published.events) = Some(hook);
    }

    /// Takes the latest published delta, if one is waiting, and clears the wake latch.
    pub fn take_delta(&self) -> Option<GridDelta> {
        let mut mailbox = lock_recover(&self.inner.published.latest);
        let delta = mailbox.take();
        self.inner
            .published
            .wake_pending
            .store(false, Ordering::Release);
        delta
    }

    /// Waits for a published delta or returns `None` after the timeout.
    pub fn wait_for_delta(&self, timeout: Duration) -> Option<GridDelta> {
        let mut mailbox = lock_recover(&self.inner.published.latest);
        if mailbox.is_some() {
            let delta = mailbox.take();
            self.inner
                .published
                .wake_pending
                .store(false, Ordering::Release);
            return delta;
        }
        let (mut mailbox, _) = self
            .inner
            .published
            .ready
            .wait_timeout(mailbox, timeout)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let delta = mailbox.take();
        self.inner
            .published
            .wake_pending
            .store(false, Ordering::Release);
        delta
    }

    /// Queries on demand whether a foreground child process appears busy inside this session.
    ///
    /// Performs no background polling and never wakes or blocks on the worker thread.
    #[must_use]
    pub fn has_foreground_child(&self) -> bool {
        if self.inner.stopped.load(Ordering::Acquire) {
            return false;
        }
        self.inner
            .foreground_probe
            .as_ref()
            .is_some_and(|probe| probe())
    }

    /// Returns how many times the worker loop woke from waiting (used by idle-CPU tests).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn worker_wake_count(&self) -> u64 {
        self.inner
            .published
            .worker_wake_count
            .load(Ordering::Acquire)
    }

    /// Returns how many wake callbacks have run for this session.
    #[must_use]
    pub fn notification_count(&self) -> u64 {
        self.inner
            .published
            .notification_count
            .load(Ordering::Acquire)
    }

    /// Returns the current supervised transport state.
    #[must_use]
    pub fn state(&self) -> TerminalSessionState {
        match self.inner.published.status.load(Ordering::Acquire) {
            2 => TerminalSessionState::Faulted,
            1 => TerminalSessionState::Exited,
            _ => TerminalSessionState::Running,
        }
    }

    /// Reports whether the worker has exited and its join handle has been consumed.
    #[must_use]
    pub fn is_worker_joined(&self) -> bool {
        !self.inner.published.running.load(Ordering::Acquire)
            && lock_recover(&self.inner.join).is_none()
    }

    /// Stops the worker, closes native handles, and returns any transport cleanup failure.
    pub fn shutdown(&self) -> io::Result<()> {
        self.inner.stop()
    }
}
