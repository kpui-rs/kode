// @author kongweiguang
#![deny(unsafe_code)]

//! Event-driven worker inbox combining bounded caller commands with a coalesced wake bit.
//!
//! Replacing `std::sync::mpsc::sync_channel` prevents two failure modes at once:
//! 1. Silent terminals block indefinitely on `Condvar::wait` with zero periodic wakeups.
//! 2. Transport wake signals from ConPTY reader/writer/exit threads coalesce into a single bit
//!    and can never be dropped when the 64-entry caller command queue is full.

use super::types::WorkerCommand;
use std::collections::VecDeque;
use std::sync::mpsc::TrySendError;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[derive(Debug)]
struct InboxState {
    commands: VecDeque<WorkerCommand>,
    capacity: usize,
    transport_wake: bool,
    disconnected: bool,
}

#[derive(Debug)]
struct InboxInner {
    state: Mutex<InboxState>,
    ready: Condvar,
}

/// Guard dropped when the last caller sender goes away so the worker observes disconnection.
#[derive(Debug)]
struct SenderLifetime {
    inner: Arc<InboxInner>,
}

impl Drop for SenderLifetime {
    fn drop(&mut self) {
        lock_recover(&self.inner.state).disconnected = true;
        self.inner.ready.notify_one();
    }
}

/// Caller-facing sender handle for queuing commands into the worker inbox.
#[derive(Clone, Debug)]
pub(in crate::session) struct WorkerSender {
    inner: Arc<InboxInner>,
    _lifetime: Arc<SenderLifetime>,
}

/// Worker-facing receiver supporting infinite blocking wait and one-shot timeouts.
#[derive(Debug)]
pub(in crate::session) struct WorkerInbox {
    inner: Arc<InboxInner>,
}

/// Outcome returned from waiting on the worker inbox.
#[derive(Debug)]
pub(in crate::session) enum InboxEvent {
    /// A caller command was popped in FIFO order.
    Command(WorkerCommand),
    /// One or more transport events (output ready, input drained, child exited) arrived.
    TransportWake,
    /// A requested one-shot deadline expired before any event arrived.
    Timeout,
    /// All senders disconnected (session dropped).
    Disconnected,
}

/// Creates a bounded command inbox paired with a non-droppable transport wake signal.
pub(in crate::session) fn worker_inbox(capacity: usize) -> (WorkerSender, WorkerInbox) {
    let inner = Arc::new(InboxInner {
        state: Mutex::new(InboxState {
            commands: VecDeque::with_capacity(capacity.min(64)),
            capacity: capacity.max(1),
            transport_wake: false,
            disconnected: false,
        }),
        ready: Condvar::new(),
    });
    let lifetime = Arc::new(SenderLifetime {
        inner: Arc::clone(&inner),
    });
    (
        WorkerSender {
            inner: Arc::clone(&inner),
            _lifetime: lifetime,
        },
        WorkerInbox { inner },
    )
}

impl WorkerSender {
    /// Queues one caller command without blocking; returns `Full` when at capacity.
    pub(in crate::session) fn try_send(
        &self,
        command: WorkerCommand,
    ) -> Result<(), TrySendError<WorkerCommand>> {
        let mut state = lock_recover(&self.inner.state);
        if state.disconnected {
            return Err(TrySendError::Disconnected(command));
        }
        if state.commands.len() >= state.capacity {
            return Err(TrySendError::Full(command));
        }
        state.commands.push_back(command);
        self.inner.ready.notify_one();
        Ok(())
    }
}

impl WorkerInbox {
    /// Returns a weak-free wake callback safe to invoke from OS reader/writer/exit threads.
    pub(in crate::session) fn wake_handle(&self) -> Arc<dyn Fn() + Send + Sync> {
        let inner = Arc::clone(&self.inner);
        Arc::new(move || {
            let mut state = lock_recover(&inner.state);
            if !state.transport_wake {
                state.transport_wake = true;
                inner.ready.notify_one();
            }
        })
    }

    /// Marks transport work pending so the next loop iteration drains without sleeping.
    pub(in crate::session) fn mark_transport_pending(&self) {
        let mut state = lock_recover(&self.inner.state);
        state.transport_wake = true;
        self.inner.ready.notify_one();
    }

    /// Blocks indefinitely (`timeout == None`) or until the one-shot timeout expires.
    pub(in crate::session) fn wait(&self, timeout: Option<Duration>) -> InboxEvent {
        let mut state = lock_recover(&self.inner.state);
        let ready = |s: &InboxState| !s.commands.is_empty() || s.transport_wake || s.disconnected;
        match timeout {
            None => {
                while !ready(&state) {
                    state = self
                        .inner
                        .ready
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
            Some(duration) => {
                let deadline = Instant::now().checked_add(duration);
                while !ready(&state) {
                    let remaining = match deadline {
                        Some(end) => end.saturating_duration_since(Instant::now()),
                        None => Duration::ZERO,
                    };
                    if remaining.is_zero() {
                        return InboxEvent::Timeout;
                    }
                    let (next, wait_result) = self
                        .inner
                        .ready
                        .wait_timeout(state, remaining)
                        .unwrap_or_else(PoisonError::into_inner);
                    state = next;
                    if wait_result.timed_out() && !ready(&state) {
                        return InboxEvent::Timeout;
                    }
                }
            }
        }
        if let Some(command) = state.commands.pop_front() {
            return InboxEvent::Command(command);
        }
        if state.transport_wake {
            state.transport_wake = false;
            return InboxEvent::TransportWake;
        }
        InboxEvent::Disconnected
    }

    /// Pops one already-queued command without blocking.
    pub(in crate::session) fn try_recv_command(&self) -> Option<WorkerCommand> {
        lock_recover(&self.inner.state).commands.pop_front()
    }
}

fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
