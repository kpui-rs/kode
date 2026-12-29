// @author kongweiguang
#![deny(unsafe_code)]

//! Safe background reader, writer, exit-watcher, and close helpers for Windows ConPTY.
//!
//! All Win32 `unsafe` calls stay isolated in `conpty_win32.rs`; this module owns the bounded
//! 4 MiB `Condvar` output queue, outgoing write queue, coalesced rising-edge wake latch, and
//! worker-thread lifecycles so the terminal worker never polls a quiet pseudo-console.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

/// Maximum buffered PTY output before the OS reader thread blocks on backpressure (4 MiB).
pub(super) const PENDING_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Read buffer size used by the blocking pipe reader thread (64 KiB).
pub(super) const READ_CHUNK_BYTES: usize = 64 * 1024;
/// Maximum bytes queued for the background writer thread before returning `WouldBlock`.
pub(super) const OUTGOING_MAX_BYTES: usize = 256 * 1024;
/// Maximum slice accepted into a single background write chunk (64 KiB).
pub(super) const WRITE_CHUNK_BYTES: usize = 64 * 1024;

/// Thread-safe event-loop wake callback installed by the terminal worker.
pub(super) type WakeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Default)]
struct OutputState {
    chunks: VecDeque<Vec<u8>>,
    front_offset: usize,
    queued_bytes: usize,
    peak_queued_bytes: usize,
    closed: bool,
    error: Option<(io::ErrorKind, String)>,
    abandoned: bool,
}

/// Bounded chunked output queue shared between the blocking pipe reader and the worker thread.
pub(super) struct OutputBuffer {
    state: Mutex<OutputState>,
    room: Condvar,
    max_bytes: usize,
    wake_latch: AtomicBool,
    wake: Mutex<Option<WakeCallback>>,
    child_exited: AtomicBool,
    exit_code: Mutex<Option<u32>>,
}

impl core::fmt::Debug for OutputBuffer {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let state = lock_recover(&self.state);
        formatter
            .debug_struct("OutputBuffer")
            .field("queued_bytes", &state.queued_bytes)
            .field("closed", &state.closed)
            .field("abandoned", &state.abandoned)
            .field("child_exited", &self.child_exited.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl Default for OutputBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputBuffer {
    /// Creates an empty 4 MiB-bounded output queue with no wake hook attached yet.
    pub(super) fn new() -> Self {
        Self::with_capacity(PENDING_MAX_BYTES)
    }

    /// Creates an empty output queue with a custom byte cap.
    pub(super) fn with_capacity(max_bytes: usize) -> Self {
        Self {
            state: Mutex::new(OutputState::default()),
            room: Condvar::new(),
            max_bytes: max_bytes.max(1),
            wake_latch: AtomicBool::new(false),
            wake: Mutex::new(None),
            child_exited: AtomicBool::new(false),
            exit_code: Mutex::new(None),
        }
    }

    /// Installs the worker wake hook and immediately signals if data or exit already arrived.
    pub(super) fn register_wake(&self, wake: WakeCallback) {
        *lock_recover(&self.wake) = Some(wake);
        let ready = {
            let state = lock_recover(&self.state);
            state.queued_bytes > 0 || state.closed || self.child_exited.load(Ordering::Acquire)
        };
        if ready {
            self.notify_output_wake();
        }
    }

    /// Coalesces output notifications so bursts fire one wake until the worker drains empty.
    fn notify_output_wake(&self) {
        if !self.wake_latch.swap(true, Ordering::AcqRel) {
            self.fire_wake_now();
        }
    }

    /// Fires the registered wake callback immediately without suppressing behind the output latch.
    pub(super) fn fire_wake_now(&self) {
        let hook = lock_recover(&self.wake).clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Appends one chunk, blocking the reader thread while the buffer holds `max_bytes` or more.
    ///
    /// Discards bytes once `abandon` has been called so `ClosePseudoConsole` never deadlocks on
    /// a full pipe during teardown.
    fn push_chunk(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut state = lock_recover(&self.state);
        if state.abandoned {
            return;
        }
        while state.queued_bytes > 0
            && state.queued_bytes.saturating_add(bytes.len()) > self.max_bytes
            && !state.abandoned
        {
            state = self
                .room
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if state.abandoned {
            return;
        }
        state.chunks.push_back(bytes.to_vec());
        state.queued_bytes = state.queued_bytes.saturating_add(bytes.len());
        state.peak_queued_bytes = state.peak_queued_bytes.max(state.queued_bytes);
        drop(state);
        self.notify_output_wake();
    }

    /// Marks the output stream closed (EOF or terminal read error) and wakes readers and worker.
    pub(super) fn mark_closed(&self, error: Option<io::Error>) {
        let mut state = lock_recover(&self.state);
        state.closed = true;
        if let Some(error) = error
            && state.error.is_none()
        {
            state.error = Some((error.kind(), error.to_string()));
        }
        self.room.notify_all();
        drop(state);
        self.fire_wake_now();
    }

    /// Records child process termination from the blocking exit-watcher thread and wakes worker.
    pub(super) fn mark_child_exited(&self, code: Option<u32>) {
        *lock_recover(&self.exit_code) = code;
        self.child_exited.store(true, Ordering::Release);
        self.fire_wake_now();
    }

    /// Discards buffered output and unblocks the reader so closing ConPTY cannot stall.
    pub(super) fn abandon(&self) {
        let mut state = lock_recover(&self.state);
        state.abandoned = true;
        state.chunks.clear();
        state.front_offset = 0;
        state.queued_bytes = 0;
        self.room.notify_all();
    }

    /// Non-blocking drain into `dst`; returns `Ok(0)` when empty or cleanly at EOF.
    pub(super) fn drain_into(&self, dst: &mut [u8]) -> io::Result<usize> {
        let mut state = lock_recover(&self.state);
        if state.queued_bytes == 0 {
            self.wake_latch.store(false, Ordering::Release);
            if state.closed
                && let Some((kind, message)) = state.error.take()
            {
                return Err(io::Error::new(kind, message));
            }
            return Ok(0);
        }
        let mut copied = 0;
        while copied < dst.len() {
            let Some(front) = state.chunks.front() else {
                break;
            };
            let front_len = front.len();
            let available = front_len - state.front_offset;
            let take = available.min(dst.len() - copied);
            dst[copied..copied + take]
                .copy_from_slice(&front[state.front_offset..state.front_offset + take]);
            copied += take;
            state.front_offset += take;
            state.queued_bytes = state.queued_bytes.saturating_sub(take);
            if state.front_offset == front_len {
                state.chunks.pop_front();
                state.front_offset = 0;
            }
        }
        if state.queued_bytes == 0 {
            self.wake_latch.store(false, Ordering::Release);
        }
        if copied > 0 {
            self.room.notify_all();
        }
        Ok(copied)
    }

    /// Reports whether unread bytes are currently waiting in the queue.
    pub(super) fn has_pending(&self) -> bool {
        lock_recover(&self.state).queued_bytes > 0
    }

    /// Reports whether the pipe reached EOF and all buffered bytes have been drained.
    pub(super) fn is_eof(&self) -> bool {
        let state = lock_recover(&self.state);
        state.queued_bytes == 0 && state.closed
    }

    /// Reports whether the child process exit watcher has observed termination.
    pub(super) fn child_exited(&self) -> bool {
        self.child_exited.load(Ordering::Acquire)
    }

    /// Returns the observed child exit code once the watcher thread completes.
    #[cfg(test)]
    pub(super) fn exit_code(&self) -> Option<u32> {
        *lock_recover(&self.exit_code)
    }

    /// Returns the highest buffered byte count observed (used for backpressure verification).
    #[cfg(test)]
    pub(super) fn peak_queued_bytes(&self) -> usize {
        lock_recover(&self.state).peak_queued_bytes
    }

    /// Reports whether the reader thread observed pipe closure.
    #[cfg(test)]
    pub(super) fn is_closed(&self) -> bool {
        lock_recover(&self.state).closed
    }
}

#[derive(Debug, Default)]
struct OutgoingState {
    chunks: VecDeque<Vec<u8>>,
    queued_bytes: usize,
    closed: bool,
}

/// Bounded outgoing queue drained by a dedicated blocking pipe writer thread.
pub(super) struct OutgoingQueue {
    state: Mutex<OutgoingState>,
    ready: Condvar,
}

impl core::fmt::Debug for OutgoingQueue {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let state = lock_recover(&self.state);
        formatter
            .debug_struct("OutgoingQueue")
            .field("queued_bytes", &state.queued_bytes)
            .field("closed", &state.closed)
            .finish_non_exhaustive()
    }
}

impl Default for OutgoingQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl OutgoingQueue {
    /// Creates an empty outgoing queue.
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(OutgoingState::default()),
            ready: Condvar::new(),
        }
    }

    /// Queues a bounded prefix without blocking the caller thread.
    pub(super) fn enqueue(&self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let mut state = lock_recover(&self.state);
        if state.closed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "ConPTY input is closed",
            ));
        }
        let room = OUTGOING_MAX_BYTES.saturating_sub(state.queued_bytes);
        if room == 0 {
            return Err(io::Error::from(io::ErrorKind::WouldBlock));
        }
        let count = bytes.len().min(WRITE_CHUNK_BYTES).min(room);
        state.chunks.push_back(bytes[..count].to_vec());
        state.queued_bytes = state.queued_bytes.saturating_add(count);
        self.ready.notify_one();
        Ok(count)
    }

    /// Closes the queue, drops unsent bytes, and wakes the writer thread to exit.
    pub(super) fn close(&self) {
        let mut state = lock_recover(&self.state);
        state.closed = true;
        state.chunks.clear();
        state.queued_bytes = 0;
        self.ready.notify_all();
    }

    fn next_chunk(&self) -> Option<Vec<u8>> {
        let mut state = lock_recover(&self.state);
        while state.chunks.is_empty() && !state.closed {
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let chunk = state.chunks.pop_front()?;
        state.queued_bytes = state.queued_bytes.saturating_sub(chunk.len());
        Some(chunk)
    }
}

/// Spawns the dedicated blocking `ReadFile` loop pushing chunks into `buffer`.
pub(super) fn spawn_reader_thread<F>(mut read_blocking: F, buffer: Arc<OutputBuffer>)
where
    F: FnMut(&mut [u8]) -> io::Result<usize> + Send + 'static,
{
    let thread_buffer = Arc::clone(&buffer);
    let spawned = thread::Builder::new()
        .name("kode-conpty-reader".to_owned())
        .spawn(move || {
            let mut scratch = vec![0_u8; READ_CHUNK_BYTES];
            loop {
                match read_blocking(&mut scratch) {
                    Ok(0) => {
                        thread_buffer.mark_closed(None);
                        break;
                    }
                    Ok(count) => {
                        thread_buffer.push_chunk(&scratch[..count]);
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        thread_buffer.mark_closed(Some(error));
                        break;
                    }
                }
            }
        });
    if let Err(error) = spawned {
        buffer.mark_closed(Some(error));
    }
}

/// Spawns the dedicated blocking `WriteFile` loop draining `outgoing`.
pub(super) fn spawn_writer_thread<F>(
    mut write_blocking: F,
    outgoing: Arc<OutgoingQueue>,
    output: Arc<OutputBuffer>,
) where
    F: FnMut(&[u8]) -> io::Result<usize> + Send + 'static,
{
    let thread_outgoing = Arc::clone(&outgoing);
    let spawned = thread::Builder::new()
        .name("kode-conpty-writer".to_owned())
        .spawn(move || {
            while let Some(chunk) = thread_outgoing.next_chunk() {
                let mut offset = 0;
                while offset < chunk.len() {
                    match write_blocking(&chunk[offset..]) {
                        Ok(0) => {
                            thread_outgoing.close();
                            output.fire_wake_now();
                            return;
                        }
                        Ok(written) => offset += written,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => {
                            thread_outgoing.close();
                            output.fire_wake_now();
                            return;
                        }
                    }
                }
                output.fire_wake_now();
            }
        });
    if spawned.is_err() {
        outgoing.close();
    }
}

/// Spawns the blocking `WaitForSingleObject(INFINITE)` exit-watcher thread.
pub(super) fn spawn_exit_watcher<F>(wait_for_exit: F, output: Arc<OutputBuffer>)
where
    F: FnOnce() -> Option<u32> + Send + 'static,
{
    let _ = thread::Builder::new()
        .name("kode-conpty-exit".to_owned())
        .spawn(move || {
            let code = wait_for_exit();
            output.mark_child_exited(code);
        });
}

/// Runs `ClosePseudoConsole` and final handle teardown off the caller thread.
///
/// Falls back inline only if spawning the teardown thread fails so handles never leak.
pub(super) fn close_in_background<F>(close_fn: F)
where
    F: FnOnce() + Send + 'static,
{
    let shared = Arc::new(Mutex::new(Some(close_fn)));
    let task = Arc::clone(&shared);
    let spawned = thread::Builder::new()
        .name("kode-conpty-close".to_owned())
        .spawn(move || {
            if let Some(run) = lock_recover(&task).take() {
                run();
            }
        });
    if spawned.is_err()
        && let Some(run) = lock_recover(&shared).take()
    {
        run();
    }
}

fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
