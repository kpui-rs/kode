// @author kongweiguang

//! Explicit close, reaper ownership, and deterministic shutdown waiting.

use super::super::TerminalSessionManager;
use super::super::state::{
    ClosePlan, ManagerInner, ManagerState, fallback_active_locked, lock_recover,
};
use super::super::types::{TerminalSessionId, TerminalSessionLifecycle};
use crate::TerminalSession;
use std::io;
use std::sync::Arc;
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
    /// This method only starts asynchronous work. Use `wait_all_for_shutdown` to join it.
    pub fn shutdown_all(&self) {
        self.inner.shutdown_all();
    }

    /// Drains completed teardown identities in completion order.
    #[must_use]
    pub fn drain_completed_teardowns(&self) -> Vec<TerminalSessionId> {
        self.inner.drain_completed()
    }

    /// Waits until all startup and teardown work is complete and every reaper handle is joined.
    ///
    /// Returns `false` on timeout. Independent closes remain available unless `shutdown_all` was called.
    pub fn wait_all_for_shutdown(&self, timeout: Duration) -> bool {
        self.inner.wait_all(timeout)
    }

    /// Returns the number of teardown operations still awaiting transport cleanup.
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

    /// Starts an independent named reaper without waiting for its transport or worker join.
    pub(super) fn send_reserved_teardown(
        self: &Arc<Self>,
        id: TerminalSessionId,
        session: TerminalSession,
    ) {
        {
            let mut state = lock_recover(&self.state);
            join_finished_reapers_locked(&mut state);
            state.pending_reaper_registrations =
                state.pending_reaper_registrations.saturating_add(1);
        }
        let weak = Arc::downgrade(self);
        let spawned = thread::Builder::new()
            .name(format!("kode-term-reap-{}", id.raw()))
            .spawn(move || {
                let result = session.shutdown();
                if let Some(inner) = weak.upgrade() {
                    let _ = inner.complete_teardown(id, result);
                }
            });
        let mut state = lock_recover(&self.state);
        state.pending_reaper_registrations = state.pending_reaper_registrations.saturating_sub(1);
        match spawned {
            Ok(handle) => state.reaper_joins.push(handle),
            Err(error) => {
                drop(state);
                let _ = self.complete_teardown(
                    id,
                    Err(io::Error::other(format!(
                        "terminal reaper thread could not start: {error}"
                    ))),
                );
                return;
            }
        }
        drop(state);
        self.changed.notify_all();
    }

    /// Publishes the final tombstone and completion only after the reaper has finished the handle.
    fn complete_teardown(&self, id: TerminalSessionId, result: io::Result<()>) -> io::Result<()> {
        let lifecycle = match &result {
            Ok(()) => TerminalSessionLifecycle::Exited { code: None },
            Err(error) => TerminalSessionLifecycle::Failed(format!("shutdown failed: {error}")),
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

    /// Waits for drained state and joins finished handles without blocking past the deadline.
    fn wait_all(&self, timeout: Duration) -> bool {
        let deadline = Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(Instant::now);
        let mut state = lock_recover(&self.state);
        loop {
            join_finished_reapers_locked(&mut state);
            if drained(&state) && state.reaper_joins.is_empty() {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let wait_for = if state.reaper_joins.is_empty() {
                remaining
            } else {
                remaining.min(Duration::from_millis(2))
            };
            let (next, _) = self
                .changed
                .wait_timeout(state, wait_for)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
        }
    }
}

/// Joins only finished handles so the state lock is never held during blocking cleanup.
fn join_finished_reapers_locked(state: &mut ManagerState) {
    let mut index = 0;
    while index < state.reaper_joins.len() {
        if state.reaper_joins[index].is_finished() {
            let handle = state.reaper_joins.swap_remove(index);
            let _ = handle.join();
        } else {
            index += 1;
        }
    }
}

/// Defines shutdown completion in terms of pending work, registration, and closed ownership.
fn drained(state: &ManagerState) -> bool {
    state.pending_spawns == 0
        && state.pending_teardowns == 0
        && state.pending_reaper_registrations == 0
        && state
            .sessions
            .values()
            .all(|entry| !entry.open && entry.session.is_none())
}
