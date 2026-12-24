// @author kongweiguang

//! Explicit close, reaper ownership, and deterministic shutdown waiting.

use super::super::TerminalSessionManager;
use super::super::state::{
    ClosePlan, ManagerInner, ManagerState, ReaperCommand, fallback_active_locked, lock_recover,
};
use super::super::types::{TerminalSessionId, TerminalSessionLifecycle};
use crate::TerminalSession;
use std::io;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

impl TerminalSessionManager {
    /// Requests closure and transfers any live handle to the reaper without joining on the caller.
    pub fn close_session_async(&self, id: TerminalSessionId) -> bool {
        self.inner.close_async(id)
    }

    /// Closes a live session synchronously; starting sessions are cancelled for async cleanup.
    pub fn close_session(&self, id: TerminalSessionId) -> io::Result<()> {
        self.inner.close_sync(id)
    }

    /// Starts explicit teardown for every entry and stops accepting new sessions.
    ///
    /// This method only enqueues work. Use `wait_all_for_shutdown` when deterministic joining is needed.
    pub fn shutdown_all(&self) {
        self.inner.shutdown_all();
    }

    /// Drains completed teardown identities in completion order.
    #[must_use]
    pub fn drain_completed_teardowns(&self) -> Vec<TerminalSessionId> {
        self.inner.drain_completed()
    }

    /// Waits until all startup and teardown work is complete and every entry is closed.
    ///
    /// After `shutdown_all`, this also stops and joins the reaper. It returns `false` on timeout;
    /// without `shutdown_all`, the reaper remains available for subsequent independent closes.
    pub fn wait_all_for_shutdown(&self, timeout: Duration) -> bool {
        self.inner.wait_all(timeout)
    }

    /// Returns the number of teardown operations still owned by the reaper.
    #[must_use]
    pub fn pending_teardown_count(&self) -> usize {
        lock_recover(&self.inner.state).pending_teardowns
    }
}

impl ManagerInner {
    /// Atomically marks closing and removes any live handle; starting entries remain pending.
    fn begin_close(self: &Arc<Self>, id: TerminalSessionId) -> ClosePlan {
        let mut completed = false;
        let plan = {
            let mut state = lock_recover(&self.state);
            let was_active = state.active == Some(id);
            let Some(entry) = state.sessions.get_mut(&id) else {
                return ClosePlan {
                    session: None,
                    found: false,
                };
            };
            if !entry.open && entry.session.is_none() {
                if was_active {
                    fallback_active_locked(&mut state, id);
                }
                return ClosePlan {
                    session: None,
                    found: false,
                };
            }
            if entry.close_requested {
                if was_active {
                    fallback_active_locked(&mut state, id);
                }
                return ClosePlan {
                    session: None,
                    found: true,
                };
            }
            entry.close_requested = true;
            let session = entry.session.take();
            if session.is_some() {
                entry.lifecycle = TerminalSessionLifecycle::Uncertain;
                state.pending_teardowns = state.pending_teardowns.saturating_add(1);
            } else if entry.spawn_pending {
                entry.lifecycle = TerminalSessionLifecycle::Uncertain;
            } else {
                entry.open = false;
                entry.close_requested = false;
                if !matches!(&entry.lifecycle, TerminalSessionLifecycle::Failed(_)) {
                    entry.lifecycle = TerminalSessionLifecycle::Exited { code: None };
                }
                state.completed_teardowns.push_back(id);
                completed = true;
            }
            if was_active {
                fallback_active_locked(&mut state, id);
            }
            ClosePlan {
                session,
                found: true,
            }
        };
        if completed {
            self.changed.notify_all();
        }
        self.notify_wake();
        plan
    }

    /// Hands the reserved handle to the reaper without waiting for process termination or joins.
    fn close_async(self: &Arc<Self>, id: TerminalSessionId) -> bool {
        let plan = self.begin_close(id);
        if let Some(session) = plan.session {
            self.send_reserved_teardown(id, session);
        }
        plan.found
    }

    /// Provides a deterministic synchronous path for tests and administrative callers.
    fn close_sync(self: &Arc<Self>, id: TerminalSessionId) -> io::Result<()> {
        let plan = self.begin_close(id);
        if !plan.found {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "terminal session is not registered",
            ));
        }
        if let Some(session) = plan.session {
            let result = session.shutdown();
            self.complete_teardown(id, result)
        } else {
            Ok(())
        }
    }

    /// Marks starting entries in the same critical section that closes admission, closing the spawn race.
    pub(crate) fn shutdown_all(self: &Arc<Self>) {
        let ids = {
            let mut state = lock_recover(&self.state);
            state.accepting = false;
            for entry in state.sessions.values_mut() {
                if entry.open && entry.spawn_pending {
                    entry.close_requested = true;
                    entry.lifecycle = TerminalSessionLifecycle::Uncertain;
                }
            }
            state.sessions.keys().copied().collect::<Vec<_>>()
        };
        for id in ids {
            self.close_async(id);
        }
        self.changed.notify_all();
        self.notify_wake();
    }

    /// Uses an unbounded handoff so the caller never waits for reaper capacity or a child join.
    pub(super) fn send_reserved_teardown(
        self: &Arc<Self>,
        id: TerminalSessionId,
        session: TerminalSession,
    ) {
        let command = ReaperCommand::Teardown { id, session };
        if let Err(error) = self.reaper_sender.send(command) {
            let ReaperCommand::Teardown { id, session } = error.0 else {
                return;
            };
            let weak = Arc::downgrade(self);
            let spawned = thread::Builder::new()
                .name(format!("kode-terminal-reaper-fallback-{}", id.raw()))
                .spawn(move || {
                    let result = session.shutdown();
                    if let Some(inner) = weak.upgrade() {
                        let _ = inner.complete_teardown(id, result);
                    }
                });
            if spawned.is_err() {
                // Thread creation failure is exceptional; retain a deterministic terminal state.
                let _ = self.complete_teardown(
                    id,
                    Err(io::Error::other("terminal reaper thread could not start")),
                );
            }
        }
    }

    /// Publishes the final tombstone and completion only after the reaper has finished the handle.
    fn complete_teardown(&self, id: TerminalSessionId, result: io::Result<()>) -> io::Result<()> {
        let lifecycle = match &result {
            Ok(()) => TerminalSessionLifecycle::Exited { code: None },
            Err(error) => TerminalSessionLifecycle::Failed(error.to_string()),
        };
        {
            let mut state = lock_recover(&self.state);
            state.pending_teardowns = state.pending_teardowns.saturating_sub(1);
            if let Some(entry) = state.sessions.get_mut(&id) {
                entry.session = None;
                entry.spawn_pending = false;
                entry.open = false;
                entry.close_requested = false;
                entry.lifecycle = lifecycle;
            }
            state.completed_teardowns.push_back(id);
            if state.active == Some(id) {
                fallback_active_locked(&mut state, id);
            }
        }
        self.changed.notify_all();
        self.notify_wake();
        result
    }

    /// Transfers the completion queue atomically so each completed ID is drained once.
    fn drain_completed(&self) -> Vec<TerminalSessionId> {
        let mut state = lock_recover(&self.state);
        std::mem::take(&mut state.completed_teardowns)
            .into_iter()
            .collect()
    }

    /// Waits on the state condition variable, then stops and joins the reaper after explicit shutdown.
    fn wait_all(&self, timeout: Duration) -> bool {
        let deadline = Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(Instant::now);
        let mut state = lock_recover(&self.state);
        loop {
            if drained(&state) {
                if state.accepting {
                    return true;
                }
                if state.reaper_finished {
                    drop(state);
                    self.join_reaper();
                    return true;
                }
                if !state.reaper_stop_requested {
                    state.reaper_stop_requested = true;
                    drop(state);
                    if self.reaper_sender.send(ReaperCommand::Stop).is_err() {
                        self.mark_reaper_finished();
                    }
                    state = lock_recover(&self.state);
                    continue;
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next, _) = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
        }
    }

    /// Records reaper termination and wakes waiters without holding the state lock during notification.
    fn mark_reaper_finished(&self) {
        let mut state = lock_recover(&self.state);
        state.reaper_stop_requested = true;
        state.reaper_finished = true;
        drop(state);
        self.changed.notify_all();
    }

    /// Serializes concurrent waiters while taking and joining the single reaper handle.
    fn join_reaper(&self) {
        let mut slot = lock_recover(&self.reaper_join);
        if let Some(handle) = slot.take() {
            let _ = handle.join();
        }
    }
}

/// Defines shutdown completion in terms of both pending work and closed ownership records.
fn drained(state: &ManagerState) -> bool {
    state.pending_spawns == 0
        && state.pending_teardowns == 0
        && state
            .sessions
            .values()
            .all(|entry| !entry.open && entry.session.is_none())
}

/// Owns blocking transport shutdown off the UI thread and stops only after prior queue records drain.
pub(crate) fn reaper_main(receiver: Receiver<ReaperCommand>, weak: Weak<ManagerInner>) {
    while let Ok(command) = receiver.recv() {
        match command {
            ReaperCommand::Teardown { id, session } => {
                let result = session.shutdown();
                if let Some(inner) = weak.upgrade() {
                    let _ = inner.complete_teardown(id, result);
                }
            }
            ReaperCommand::Stop => break,
        }
    }
    if let Some(inner) = weak.upgrade() {
        inner.mark_reaper_finished();
    }
}
