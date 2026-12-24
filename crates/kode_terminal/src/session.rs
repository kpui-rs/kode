// @author kongweiguang

//! Bounded terminal session API with explicit write credit and worker supervision.

mod credit;
mod worker;

#[cfg(test)]
mod tests;

use crate::GridDelta;
use credit::{CreditLedger, WriteReceipt, lock_recover};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use worker::{TransportSpec, WorkerCommand};

pub use credit::{CancellationToken, WRITE_CREDIT_BYTES, WriteReport};

const COMMAND_CAPACITY: usize = 64;
const COMMAND_BYTE_LIMIT: usize = 64 * 1024;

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

#[derive(Debug)]
pub(super) struct PublishedState {
    pub(super) latest: Mutex<Option<GridDelta>>,
    pub(super) ready: Condvar,
    pub(super) running: AtomicBool,
    pub(super) status: AtomicU8,
    pub(super) notification_count: AtomicU64,
}

struct SessionInner {
    sender: SyncSender<WorkerCommand>,
    published: Arc<PublishedState>,
    credit: Arc<CreditLedger>,
    join: Mutex<Option<JoinHandle<()>>>,
    paste_lock: Mutex<()>,
    next_sequence: AtomicU64,
    stopped: AtomicBool,
}

impl SessionInner {
    fn stop(&self) -> io::Result<()> {
        if !self.stopped.swap(true, Ordering::AcqRel) {
            self.published.running.store(false, Ordering::Release);
            self.credit.stop();
            let _ = self.sender.try_send(WorkerCommand::Shutdown);
            self.published.ready.notify_all();
        }
        let mut join = lock_recover(&self.join);
        if let Some(worker) = join.take() {
            worker
                .join()
                .map_err(|_| io::Error::other("terminal worker panicked"))?;
        }
        Ok(())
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
        crate::pty_unix::validate_dimensions(cols, rows)
            .map_err(crate::UnixPtyError::into_io_error)?;
        Self::start(cols, rows, TransportSpec::Pty(command.into()), wake)
    }

    /// Starts a Windows ConPTY session and waits for child creation to finish.
    pub fn spawn_conpty(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start(cols, rows, TransportSpec::ConPty(command.into()), wake)
    }

    /// Starts a single-binary helper session and waits for helper startup.
    pub fn spawn_helper_session(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start(cols, rows, TransportSpec::Helper(command.into()), wake)
    }

    fn start(
        cols: u16,
        rows: u16,
        transport: TransportSpec,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let (sender, receiver) = sync_channel(COMMAND_CAPACITY);
        let published = Arc::new(PublishedState {
            latest: Mutex::new(None),
            ready: Condvar::new(),
            running: AtomicBool::new(true),
            status: AtomicU8::new(TerminalSessionState::Running as u8),
            notification_count: AtomicU64::new(0),
        });
        let credit = Arc::new(CreditLedger::new());
        let worker_state = Arc::clone(&published);
        let worker_credit = Arc::clone(&credit);
        let (ready_sender, ready_receiver) = sync_channel(1);
        let worker = worker::spawn_worker(worker::WorkerStart {
            receiver,
            published: worker_state,
            credit: worker_credit,
            wake,
            cols,
            rows,
            transport,
            ready: ready_sender,
        })?;
        match ready_receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                inner: Arc::new(SessionInner {
                    sender,
                    published,
                    credit,
                    join: Mutex::new(Some(worker)),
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
        let (sender, _) = sync_channel(1);
        let credit = Arc::new(CreditLedger::new());
        credit.stop();
        Self {
            inner: Arc::new(SessionInner {
                sender,
                published: Arc::new(PublishedState {
                    latest: Mutex::new(None),
                    ready: Condvar::new(),
                    running: AtomicBool::new(false),
                    status: AtomicU8::new(TerminalSessionState::Exited as u8),
                    notification_count: AtomicU64::new(0),
                }),
                credit,
                join: Mutex::new(None),
                paste_lock: Mutex::new(()),
                next_sequence: AtomicU64::new(1),
                stopped: AtomicBool::new(true),
            }),
        }
    }

    /// Tries to queue one command without waiting for worker capacity.
    pub fn send(&self, command: TerminalCommand) -> io::Result<()> {
        match command {
            TerminalCommand::WriteBytes(bytes) => self.feed_bytes(&bytes),
            TerminalCommand::Resize { cols, rows } => self.resize(cols, rows),
            TerminalCommand::RequestFullSync => self.request_full_sync(),
            TerminalCommand::Shutdown => self.shutdown(),
        }
    }

    /// Queues one input chunk without waiting for transport or command-queue capacity.
    pub fn feed_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > COMMAND_BYTE_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "terminal write exceeds 64 KiB; use write_paste_chunked",
            ));
        }
        if bytes.is_empty() {
            return Ok(());
        }
        self.inner.credit.reserve(bytes.len(), false, None)?;
        let receipt = Arc::new(WriteReceipt::default());
        let command = WorkerCommand::Write {
            sequence: self.next_sequence(),
            bytes: bytes.to_vec(),
            receipt,
        };
        match self.inner.sender.try_send(command) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.inner.credit.rollback_reservation(bytes.len());
                Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "terminal command queue is full",
                ))
            }
            Err(TrySendError::Disconnected(_)) => {
                self.inner.credit.rollback_reservation(bytes.len());
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "terminal worker exited",
                ))
            }
        }
    }

    /// Sends a paste in bounded chunks and waits for explicit transport acknowledgements.
    pub fn write_paste_chunked(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> WriteReport {
        self.write_paste_observed(bytes, cancellation, |_| {})
    }

    fn write_paste_observed(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
        mut on_queued: impl FnMut(usize),
    ) -> WriteReport {
        let _paste = lock_recover(&self.inner.paste_lock);
        let mut receipts = Vec::<(Arc<WriteReceipt>, usize)>::new();
        let mut queued = 0;
        let mut queue_failed = false;
        while queued < bytes.len() && !cancellation.is_cancelled() {
            let count = (bytes.len() - queued).min(COMMAND_BYTE_LIMIT);
            if self
                .inner
                .credit
                .reserve(count, true, Some(cancellation))
                .is_err()
            {
                break;
            }
            let receipt = Arc::new(WriteReceipt::default());
            let command = WorkerCommand::Write {
                sequence: self.next_sequence(),
                bytes: bytes[queued..queued + count].to_vec(),
                receipt: Arc::clone(&receipt),
            };
            let mut command = command;
            loop {
                match self.inner.sender.try_send(command) {
                    Ok(()) => {
                        receipts.push((receipt, count));
                        queued += count;
                        on_queued(queued);
                        break;
                    }
                    Err(TrySendError::Full(returned)) if !cancellation.is_cancelled() => {
                        command = returned;
                        self.inner.credit.wait_for_credit(cancellation);
                    }
                    Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                        self.inner.credit.rollback_reservation(count);
                        queue_failed = true;
                        break;
                    }
                }
            }
            if queue_failed || self.inner.credit.terminal_faulted() {
                break;
            }
        }
        let mut acked = 0;
        for (receipt, count) in receipts {
            let (chunk_acked, _) = receipt.wait_complete(count, &self.inner.credit);
            acked += chunk_acked;
        }
        WriteReport {
            queued_bytes: queued,
            acked_bytes: acked,
            cancelled_bytes: bytes.len().saturating_sub(queued),
            failed_bytes: queued.saturating_sub(acked),
        }
    }

    /// Queues a debounced terminal resize.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        self.send_control(WorkerCommand::Resize { cols, rows })
    }

    /// Requests a complete screen repaint at the next frame boundary.
    pub fn request_full_sync(&self) -> io::Result<()> {
        self.send_control(WorkerCommand::RequestFullSync)
    }

    /// Takes the latest published delta, if one is waiting.
    pub fn take_delta(&self) -> Option<GridDelta> {
        lock_recover(&self.inner.published.latest).take()
    }

    /// Waits for a published delta or returns `None` after the timeout.
    pub fn wait_for_delta(&self, timeout: Duration) -> Option<GridDelta> {
        let mut mailbox = lock_recover(&self.inner.published.latest);
        if mailbox.is_some() {
            return mailbox.take();
        }
        let (mut mailbox, _) = self
            .inner
            .published
            .ready
            .wait_timeout(mailbox, timeout)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        mailbox.take()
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

    /// Stops the worker, closes native handles, and waits for its bounded cleanup path.
    pub fn shutdown(&self) -> io::Result<()> {
        self.inner.stop()
    }

    fn next_sequence(&self) -> u64 {
        self.inner.next_sequence.fetch_add(1, Ordering::AcqRel)
    }

    fn send_control(&self, command: WorkerCommand) -> io::Result<()> {
        if self.inner.stopped.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "terminal session is stopped",
            ));
        }
        self.inner
            .sender
            .try_send(command)
            .map_err(|error| match error {
                TrySendError::Full(_) => {
                    io::Error::new(io::ErrorKind::WouldBlock, "terminal command queue is full")
                }
                TrySendError::Disconnected(_) => {
                    io::Error::new(io::ErrorKind::BrokenPipe, "terminal worker exited")
                }
            })
    }
}
