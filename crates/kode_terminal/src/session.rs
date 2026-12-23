// @author kongweiguang

//! Bounded PTY worker, loopback byte feeding, and frame-paced immutable delta mailbox.

use crate::conpty_win32::ConPty;
use crate::grid::TermGrid;
use crate::utf8_stream::{Utf8Output, Utf8StreamDecoder};
use crate::vt_parser::VtParser;
use crate::{GridDelta, TerminalRevision};
use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const COMMAND_CAPACITY: usize = 64;
const COMMAND_BYTE_LIMIT: usize = 64 * 1024;
const PENDING_WRITE_LIMIT: usize = 256 * 1024;
const FRAME_INTERVAL: Duration = Duration::from_micros(4167);
const IDLE_POLL: Duration = Duration::from_millis(2);
const NATIVE_READ_CAPACITY: usize = 16 * 1024;

/// Bounded command accepted by a terminal session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalCommand {
    /// Sends bytes to a native child, or treats them as terminal output in loopback mode.
    WriteBytes(Vec<u8>),
    /// Changes the grid and native pseudo-console dimensions.
    Resize { cols: u16, rows: u16 },
    /// Requests a complete immutable screen snapshot.
    RequestFullSync,
    /// Stops the worker and reaps its child process.
    Shutdown,
}

#[derive(Debug)]
struct PublishedState {
    latest: Mutex<Option<GridDelta>>,
    ready: Condvar,
    running: AtomicBool,
    notification_count: AtomicU64,
}

struct SessionInner {
    sender: SyncSender<TerminalCommand>,
    published: Arc<PublishedState>,
    join: Mutex<Option<JoinHandle<()>>>,
    stopped: AtomicBool,
}

impl SessionInner {
    fn stop(&self) -> io::Result<()> {
        if !self.stopped.swap(true, Ordering::AcqRel) {
            self.published.running.store(false, Ordering::Release);
            let _ = self.sender.try_send(TerminalCommand::Shutdown);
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
            .field("stopped", &self.inner.stopped.load(Ordering::Acquire))
            .field(
                "worker_running",
                &self.inner.published.running.load(Ordering::Acquire),
            )
            .finish()
    }
}

impl TerminalSession {
    /// Starts an in-memory loopback session useful for headless use and deterministic tests.
    #[must_use]
    pub fn new(cols: u16, rows: u16, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        match Self::start(cols, rows, None, wake) {
            Ok(session) => session,
            Err(_) => Self::fallback_stopped(),
        }
    }

    /// Starts a Windows ConPTY session and waits for child creation to finish.
    pub fn spawn_conpty(
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start(cols, rows, Some(command.into()), wake)
    }

    fn start(
        cols: u16,
        rows: u16,
        command: Option<String>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let (sender, receiver) = sync_channel(COMMAND_CAPACITY);
        let published = Arc::new(PublishedState {
            latest: Mutex::new(None),
            ready: Condvar::new(),
            running: AtomicBool::new(true),
            notification_count: AtomicU64::new(0),
        });
        let worker_state = Arc::clone(&published);
        let (ready_sender, ready_receiver) = sync_channel(1);
        let worker = thread::Builder::new()
            .name("kode-terminal-pty".to_owned())
            .spawn(move || {
                worker_entry(
                    receiver,
                    worker_state,
                    wake,
                    cols,
                    rows,
                    command,
                    ready_sender,
                );
            })?;
        match ready_receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                inner: Arc::new(SessionInner {
                    sender,
                    published,
                    join: Mutex::new(Some(worker)),
                    stopped: AtomicBool::new(false),
                }),
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                let _ = sender.try_send(TerminalCommand::Shutdown);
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
        Self {
            inner: Arc::new(SessionInner {
                sender,
                published: Arc::new(PublishedState {
                    latest: Mutex::new(None),
                    ready: Condvar::new(),
                    running: AtomicBool::new(false),
                    notification_count: AtomicU64::new(0),
                }),
                join: Mutex::new(None),
                stopped: AtomicBool::new(true),
            }),
        }
    }

    /// Tries to queue one command without waiting for worker capacity.
    pub fn send(&self, command: TerminalCommand) -> io::Result<()> {
        if matches!(&command, TerminalCommand::Shutdown) {
            return self.shutdown();
        }
        if self.inner.stopped.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "terminal session is stopped",
            ));
        }
        if let TerminalCommand::WriteBytes(bytes) = &command
            && bytes.len() > COMMAND_BYTE_LIMIT
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "terminal write exceeds 64 KiB",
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

    /// Queues bytes to the child or loopback parser without blocking the caller.
    pub fn feed_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        self.send(TerminalCommand::WriteBytes(bytes.to_vec()))
    }

    /// Queues a debounced terminal resize.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        self.send(TerminalCommand::Resize { cols, rows })
    }

    /// Requests a complete screen repaint at the next frame boundary.
    pub fn request_full_sync(&self) -> io::Result<()> {
        self.send(TerminalCommand::RequestFullSync)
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
}

fn worker_entry(
    receiver: Receiver<TerminalCommand>,
    published: Arc<PublishedState>,
    wake: Arc<dyn Fn() + Send + Sync>,
    cols: u16,
    rows: u16,
    command: Option<String>,
    ready: SyncSender<io::Result<()>>,
) {
    let native = match command {
        Some(command) => match ConPty::spawn(&command, cols, rows) {
            Ok(pty) => Some(pty),
            Err(error) => {
                let _ = ready.send(Err(error));
                published.running.store(false, Ordering::Release);
                return;
            }
        },
        None => None,
    };
    let _ = ready.send(Ok(()));
    worker_loop(receiver, published, wake, cols, rows, native);
}

fn worker_loop(
    receiver: Receiver<TerminalCommand>,
    published: Arc<PublishedState>,
    wake: Arc<dyn Fn() + Send + Sync>,
    cols: u16,
    rows: u16,
    mut native: Option<ConPty>,
) {
    let mut grid = TermGrid::new(cols, rows);
    let mut decoder = Utf8StreamDecoder::new();
    let mut parser = VtParser::new();
    let mut pending_writes: VecDeque<(Vec<u8>, usize)> = VecDeque::new();
    let mut pending_write_bytes = 0_usize;
    let mut last_revision = TerminalRevision::INITIAL;
    let mut next_frame = Instant::now() + FRAME_INTERVAL;
    let mut read_buffer = [0_u8; NATIVE_READ_CAPACITY];

    loop {
        if !published.running.load(Ordering::Acquire) {
            break;
        }
        if let Some(pty) = native.as_mut() {
            pump_native_output(pty, &mut read_buffer, &mut decoder, &mut parser, &mut grid);
            pump_pending_write(pty, &mut pending_writes, &mut pending_write_bytes);
        }
        let now = Instant::now();
        let until_frame = next_frame.saturating_duration_since(now);
        let timeout = until_frame.min(IDLE_POLL);
        match receiver.recv_timeout(timeout) {
            Ok(command) => process_command(
                command,
                native.as_mut(),
                &mut pending_writes,
                &mut pending_write_bytes,
                &mut decoder,
                &mut parser,
                &mut grid,
            ),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        while let Ok(command) = receiver.try_recv() {
            process_command(
                command,
                native.as_mut(),
                &mut pending_writes,
                &mut pending_write_bytes,
                &mut decoder,
                &mut parser,
                &mut grid,
            );
        }
        if published.running.load(Ordering::Acquire) && Instant::now() >= next_frame {
            if lock_recover(&published.latest).is_some() {
                grid.request_full_repaint();
            }
            if let Some(delta) = grid.take_delta(last_revision) {
                last_revision = delta.target_revision();
                let mut mailbox = lock_recover(&published.latest);
                let notify = mailbox.is_none();
                *mailbox = Some(delta);
                drop(mailbox);
                published.ready.notify_all();
                if notify {
                    published.notification_count.fetch_add(1, Ordering::AcqRel);
                    wake();
                }
            }
            next_frame = Instant::now() + FRAME_INTERVAL;
        }
    }
    decoder.finish(&mut ParserTarget {
        parser: &mut parser,
        sink: &mut grid,
    });
    if let Some(mut pty) = native.take() {
        let _ = pty.shutdown();
    }
    published.running.store(false, Ordering::Release);
    published.ready.notify_all();
}

fn process_command(
    command: TerminalCommand,
    native: Option<&mut ConPty>,
    pending_writes: &mut VecDeque<(Vec<u8>, usize)>,
    pending_write_bytes: &mut usize,
    decoder: &mut Utf8StreamDecoder,
    parser: &mut VtParser,
    grid: &mut TermGrid,
) {
    match command {
        TerminalCommand::WriteBytes(bytes) => {
            if let Some(pty) = native {
                if pending_write_bytes.saturating_add(bytes.len()) <= PENDING_WRITE_LIMIT {
                    *pending_write_bytes += bytes.len();
                    pending_writes.push_back((bytes, 0));
                    pump_pending_write(pty, pending_writes, pending_write_bytes);
                }
            } else {
                decoder.feed(&bytes, &mut ParserTarget { parser, sink: grid });
            }
        }
        TerminalCommand::Resize { cols, rows } => {
            grid.resize(cols, rows);
            if let Some(pty) = native {
                let _ = pty.resize(cols, rows);
            }
        }
        TerminalCommand::RequestFullSync => grid.request_full_repaint(),
        TerminalCommand::Shutdown => {}
    }
}

fn pump_native_output(
    pty: &mut ConPty,
    buffer: &mut [u8],
    decoder: &mut Utf8StreamDecoder,
    parser: &mut VtParser,
    grid: &mut TermGrid,
) {
    for _ in 0..8 {
        match pty.try_read(buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => decoder.feed(&buffer[..count], &mut ParserTarget { parser, sink: grid }),
        }
    }
}

fn pump_pending_write(
    pty: &mut ConPty,
    pending: &mut VecDeque<(Vec<u8>, usize)>,
    pending_bytes: &mut usize,
) {
    loop {
        let Some((bytes, offset)) = pending.front() else {
            return;
        };
        if *offset >= bytes.len() {
            if let Some((done, _)) = pending.pop_front() {
                *pending_bytes = pending_bytes.saturating_sub(done.len());
            }
            continue;
        }
        match pty.write_bytes(&bytes[*offset..]) {
            Ok(0) => return,
            Ok(written) => {
                if let Some((_, offset)) = pending.front_mut() {
                    *offset += written;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
            Err(_) => {
                if let Some((failed, _)) = pending.pop_front() {
                    *pending_bytes = pending_bytes.saturating_sub(failed.len());
                }
            }
        }
    }
}

struct ParserTarget<'a> {
    parser: &'a mut VtParser,
    sink: &'a mut TermGrid,
}

impl Utf8Output for ParserTarget<'_> {
    fn ascii_run(&mut self, bytes: &[u8]) {
        self.parser.feed_ascii(bytes, self.sink);
    }

    fn scalar(&mut self, value: char) {
        self.parser.feed_char(value, self.sink);
    }
}

fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
