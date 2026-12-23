// @author kongweiguang

//! Per-session write credit, cancellation, and exact paste accounting.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Maximum input bytes submitted but not yet acknowledged by one terminal session.
pub const WRITE_CREDIT_BYTES: usize = 256 * 1024;

/// Cancellation flag checked between paste chunks and while waiting for write credit.
#[derive(Clone, Debug, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Creates a live cancellation token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation of work that has not yet been submitted.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Reports whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// Exact accounting for a chunked write operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteReport {
    /// Bytes accepted by the session transport.
    pub queued_bytes: usize,
    /// Queued bytes acknowledged as written to the child or loopback parser.
    pub acked_bytes: usize,
    /// Bytes left unsent after cancellation or transport failure.
    pub cancelled_bytes: usize,
    /// Queued bytes the transport could not acknowledge before it faulted.
    pub failed_bytes: usize,
}

#[derive(Debug, Default)]
struct ReceiptState {
    acked: usize,
    failed: bool,
}

/// Completion counter attached to one queued input chunk.
#[derive(Debug, Default)]
pub(crate) struct WriteReceipt {
    state: Mutex<ReceiptState>,
    changed: Condvar,
}

impl WriteReceipt {
    pub(crate) fn acknowledge(&self, amount: usize) {
        let mut state = lock_recover(&self.state);
        state.acked = state.acked.saturating_add(amount);
        self.changed.notify_all();
    }

    pub(crate) fn fail(&self) {
        lock_recover(&self.state).failed = true;
        self.changed.notify_all();
    }

    pub(crate) fn wait_complete(&self, expected: usize, ledger: &CreditLedger) -> (usize, bool) {
        let mut state = lock_recover(&self.state);
        while state.acked < expected && !state.failed && !ledger.terminal_faulted() {
            state = self
                .changed
                .wait_timeout(state, Duration::from_millis(10))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        (
            state.acked.min(expected),
            state.failed || ledger.terminal_faulted(),
        )
    }
}

#[derive(Debug, Default)]
struct CreditState {
    in_flight: usize,
    faulted: bool,
    stopped: bool,
}

/// Shared credit window used by the API caller and the worker acknowledgement path.
#[derive(Debug)]
pub(crate) struct CreditLedger {
    state: Mutex<CreditState>,
    changed: Condvar,
}

impl CreditLedger {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(CreditState::default()),
            changed: Condvar::new(),
        }
    }

    pub(crate) fn reserve(
        &self,
        amount: usize,
        wait: bool,
        cancellation: Option<&CancellationToken>,
    ) -> io::Result<()> {
        if amount > WRITE_CREDIT_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "write request exceeds session credit",
            ));
        }
        let mut state = lock_recover(&self.state);
        loop {
            if state.faulted || state.stopped {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "terminal transport has exited",
                ));
            }
            if cancellation.is_some_and(CancellationToken::is_cancelled) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "paste was cancelled before submission",
                ));
            }
            if state.in_flight + amount <= WRITE_CREDIT_BYTES {
                state.in_flight += amount;
                return Ok(());
            }
            if !wait {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "terminal write credit is exhausted",
                ));
            }
            let result = self
                .changed
                .wait_timeout(state, Duration::from_millis(10))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = result.0;
        }
    }

    pub(crate) fn rollback_reservation(&self, amount: usize) {
        let mut state = lock_recover(&self.state);
        state.in_flight = state.in_flight.saturating_sub(amount);
        self.changed.notify_all();
    }

    pub(crate) fn acknowledge(&self, amount: usize) {
        let mut state = lock_recover(&self.state);
        state.in_flight = state.in_flight.saturating_sub(amount);
        self.changed.notify_all();
    }

    pub(crate) fn fail(&self) {
        let mut state = lock_recover(&self.state);
        state.faulted = true;
        state.in_flight = 0;
        self.changed.notify_all();
    }

    pub(crate) fn stop(&self) {
        let mut state = lock_recover(&self.state);
        state.stopped = true;
        self.changed.notify_all();
    }

    pub(crate) fn wait_for_credit(&self, cancellation: &CancellationToken) {
        let state = lock_recover(&self.state);
        if state.in_flight == 0 || state.faulted || state.stopped || cancellation.is_cancelled() {
            return;
        }
        let _ = self
            .changed
            .wait_timeout(state, Duration::from_millis(10))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }

    pub(crate) fn terminal_faulted(&self) -> bool {
        let state = lock_recover(&self.state);
        state.faulted || state.stopped
    }

    pub(crate) fn in_flight(&self) -> usize {
        lock_recover(&self.state).in_flight
    }
}

pub(crate) fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
