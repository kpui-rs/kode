// @author kongweiguang
#![deny(unsafe_code)]

//! Worker-thread state transitions, retained failures, and durable acknowledgements.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::{RecoveryTask, Shared};

/// Runs tasks in FIFO order and never acknowledges a failed task as durable.
pub(super) fn worker_main(shared: Arc<Shared>) {
    let mut shutdown_retry_used = false;
    loop {
        let task = match next_task(&shared) {
            Ok(Some(task)) => task,
            Ok(None) | Err(()) => return,
        };
        let result = task.run();
        let revision = task.completed_revision();
        let reserved = task.reserved_bytes();
        let mut state = match shared.state.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        state.active = false;
        match result {
            Ok(()) => {
                state.queued_bytes = state.queued_bytes.saturating_sub(reserved);
                state.degraded = false;
                state.retry_requested = false;
                shared.degraded.store(false, Ordering::Release);
                if let Some(revision) = revision {
                    let _ = shared.durable.fetch_max(revision.raw(), Ordering::AcqRel);
                }
            }
            Err(_) => {
                state.queue.push_front(task);
                state.degraded = true;
                shared.degraded.store(true, Ordering::Release);
                if state.shutdown && shutdown_retry_used {
                    state.finished = true;
                    shared.changed.notify_all();
                    return;
                }
                if state.shutdown {
                    shutdown_retry_used = true;
                    state.retry_requested = true;
                }
            }
        }
        shared.changed.notify_all();
    }
}

/// Pops one task or exits after a clean shutdown. Poisoning is an explicit stop.
fn next_task(shared: &Arc<Shared>) -> Result<Option<Box<dyn RecoveryTask>>, ()> {
    let mut state = shared.state.lock().map_err(|_| ())?;
    loop {
        if state.shutdown && state.queue.is_empty() && !state.active {
            state.finished = true;
            shared.changed.notify_all();
            return Ok(None);
        }
        if state.degraded && !state.retry_requested && !state.shutdown {
            state = shared.changed.wait(state).map_err(|_| ())?;
            continue;
        }
        if let Some(task) = state.queue.pop_front() {
            state.active = true;
            // Consume a retry only when execution actually starts. A request that
            // arrives while this task is running remains pending for the next attempt.
            state.retry_requested = false;
            return Ok(Some(task));
        }
        if state.shutdown {
            state.finished = true;
            shared.changed.notify_all();
            return Ok(None);
        }
        state = shared.changed.wait(state).map_err(|_| ())?;
    }
}
