// @author kongweiguang

//! Decoupled multi-session ownership, view metadata, and close-confirmation policy.
//!
//! The manager owns session handles, not views. Detaching or moving a view only edits metadata;
//! explicit close and shutdown operations transfer handles to the teardown path.
//!
//! Wake notifications use a rising-edge latch. Consumers call `begin_drain` before draining all
//! session mailboxes, then `finish_drain(true)` when work remains; this coalesces bursts without
//! losing the final edge. Wake callbacks must only signal the event loop, never join a worker.

mod runtime;
mod state;
mod types;

#[cfg(test)]
mod fault_tests;
#[cfg(test)]
mod tests;

pub use types::*;

use crate::{GridDelta, PtyTransport, TerminalSession};
use kpui::platform::CoalescedWaker;
use state::{ManagerInner, ManagerState, lock_recover};
use std::io;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;

/// Owns independent terminal sessions and their non-owning view metadata.
pub struct TerminalSessionManager {
    pub(crate) inner: Arc<ManagerInner>,
}

impl TerminalSessionManager {
    /// Creates a manager with an injectable rising-edge wake notifier.
    #[must_use]
    pub fn new(wake: TerminalWakeNotifier) -> Self {
        let (sender, receiver) = channel();
        let inner = Arc::new(ManagerInner {
            state: Mutex::new(ManagerState {
                sessions: Default::default(),
                active: None,
                next_id: 1,
                accepting: true,
                pending_spawns: 0,
                pending_teardowns: 0,
                completed_teardowns: Default::default(),
                reaper_stop_requested: false,
                reaper_finished: false,
            }),
            changed: Default::default(),
            wake,
            wake_latch: CoalescedWaker::new(),
            reaper_sender: sender,
            reaper_join: Mutex::new(None),
        });
        let weak = Arc::downgrade(&inner);
        let reaper = thread::Builder::new()
            .name("kode-terminal-reaper".to_owned())
            .spawn(move || runtime::reaper_main(receiver, weak));
        if let Ok(handle) = reaper {
            *lock_recover(&inner.reaper_join) = Some(handle);
        }
        Self { inner }
    }

    /// Creates a manager whose wake hook is a no-op, useful for headless tests.
    #[must_use]
    pub fn headless() -> Self {
        Self::new(Arc::new(|| {}))
    }

    /// Inserts an already-started session with default metadata.
    ///
    /// The session remains owned by the manager until an explicit close operation.
    pub fn insert_session(&self, session: TerminalSession) -> TerminalSessionId {
        self.insert_session_with_metadata(session, TerminalSessionMetadata::default())
    }

    /// Inserts an already-started session and attaches manager lifecycle notifications.
    pub fn insert_session_with_metadata(
        &self,
        session: TerminalSession,
        metadata: TerminalSessionMetadata,
    ) -> TerminalSessionId {
        self.inner.insert_session(session, metadata)
    }

    /// Starts an injected transport synchronously for deterministic tests.
    pub fn spawn_with_transport(
        &self,
        cols: u16,
        rows: u16,
        transport: Box<dyn PtyTransport>,
    ) -> io::Result<TerminalSessionId> {
        self.spawn_with_transport_and_metadata(
            cols,
            rows,
            transport,
            TerminalSessionMetadata::default(),
        )
    }

    /// Starts an injected transport synchronously with explicit metadata.
    pub fn spawn_with_transport_and_metadata(
        &self,
        cols: u16,
        rows: u16,
        transport: Box<dyn PtyTransport>,
        metadata: TerminalSessionMetadata,
    ) -> io::Result<TerminalSessionId> {
        self.inner
            .spawn_with_transport(cols, rows, transport, metadata)
    }

    /// Returns a clone of the live handle without transferring ownership.
    #[must_use]
    pub fn session(&self, id: TerminalSessionId) -> Option<TerminalSession> {
        lock_recover(&self.inner.state)
            .sessions
            .get(&id)
            .and_then(|entry| entry.session.clone())
    }

    /// Alias for `session` for callers using getter-style naming.
    #[must_use]
    pub fn get_session(&self, id: TerminalSessionId) -> Option<TerminalSession> {
        self.session(id)
    }

    /// Takes the latest delta for one session without affecting any other session.
    #[must_use]
    pub fn take_delta(&self, id: TerminalSessionId) -> Option<GridDelta> {
        self.session(id).and_then(|session| session.take_delta())
    }

    /// Returns immutable summaries ordered by stable session identity.
    #[must_use]
    pub fn summaries(&self) -> Vec<TerminalSessionSummary> {
        lock_recover(&self.inner.state)
            .sessions
            .iter()
            .map(|(id, entry)| entry.summary(*id))
            .collect()
    }

    /// Alias for `summaries` for tab-strip callers.
    #[must_use]
    pub fn sessions(&self) -> Vec<TerminalSessionSummary> {
        self.summaries()
    }

    /// Returns one immutable summary, if the identity is registered.
    #[must_use]
    pub fn summary(&self, id: TerminalSessionId) -> Option<TerminalSessionSummary> {
        lock_recover(&self.inner.state)
            .sessions
            .get(&id)
            .map(|entry| entry.summary(id))
    }

    /// Returns the selected session identity, if any.
    #[must_use]
    pub fn active_session_id(&self) -> Option<TerminalSessionId> {
        lock_recover(&self.inner.state).active
    }

    /// Selects an open session without changing its transport or view ownership.
    pub fn set_active_session(&self, id: TerminalSessionId) -> bool {
        let mut state = lock_recover(&self.inner.state);
        let valid = state
            .sessions
            .get(&id)
            .is_some_and(|entry| entry.open && !entry.close_requested);
        if valid {
            state.active = Some(id);
        }
        valid
    }

    /// Changes only view attachment and dock metadata; the PTY is deliberately untouched.
    pub fn reattach_view(
        &self,
        id: TerminalSessionId,
        attached: bool,
        dock_slot: Option<TerminalDockSlot>,
    ) -> bool {
        let mut state = lock_recover(&self.inner.state);
        let Some(entry) = state.sessions.get_mut(&id) else {
            return false;
        };
        if !entry.open {
            return false;
        }
        entry.view = TerminalViewAttachment::new(attached, dock_slot);
        true
    }

    /// Detaches a view while preserving the underlying session and all output state.
    pub fn detach_view(&self, id: TerminalSessionId) -> bool {
        self.reattach_view(id, false, None)
    }

    /// Hides a view using the same non-destructive path as detaching it.
    pub fn hide_view(&self, id: TerminalSessionId) -> bool {
        self.detach_view(id)
    }

    /// Reattaches a view at an opaque dock reference without recreating the session.
    pub fn reattach_view_to_dock(
        &self,
        id: TerminalSessionId,
        dock_slot: impl Into<TerminalDockSlot>,
    ) -> bool {
        self.reattach_view(id, true, Some(dock_slot.into()))
    }

    /// Updates the display title without touching the transport.
    pub fn set_title(&self, id: TerminalSessionId, title: impl Into<String>) -> bool {
        self.update_metadata(id, |metadata| {
            *metadata = metadata.clone().with_title(title);
        })
    }

    /// Updates the shell/cwd label without touching the transport.
    pub fn set_shell_cwd_label(&self, id: TerminalSessionId, label: impl Into<String>) -> bool {
        self.update_metadata(id, |metadata| {
            *metadata = metadata.clone().with_shell_cwd_label(label);
        })
    }

    /// Serializes metadata edits with lifecycle transitions while leaving the transport untouched.
    fn update_metadata(
        &self,
        id: TerminalSessionId,
        update: impl FnOnce(&mut TerminalSessionMetadata),
    ) -> bool {
        let mut state = lock_recover(&self.inner.state);
        let Some(entry) = state.sessions.get_mut(&id) else {
            return false;
        };
        if !entry.open {
            return false;
        }
        update(&mut entry.metadata);
        true
    }

    /// Returns sessions for which the supplied close policy requires confirmation.
    #[must_use]
    pub fn sessions_requiring_close_confirmation(
        &self,
        policy: TerminalConfirmClose,
    ) -> Vec<TerminalSessionSummary> {
        lock_recover(&self.inner.state)
            .sessions
            .iter()
            .filter(|(_, entry)| {
                entry.open
                    && match policy {
                        TerminalConfirmClose::Never => false,
                        TerminalConfirmClose::Running => matches!(
                            &entry.lifecycle,
                            TerminalSessionLifecycle::Starting
                                | TerminalSessionLifecycle::Running
                                | TerminalSessionLifecycle::Uncertain
                        ),
                        TerminalConfirmClose::Always => true,
                    }
            })
            .map(|(id, entry)| entry.summary(*id))
            .collect()
    }

    /// Returns the number of open entries, including starting and closing entries.
    #[must_use]
    pub fn open_session_count(&self) -> usize {
        lock_recover(&self.inner.state)
            .sessions
            .values()
            .filter(|entry| entry.open)
            .count()
    }

    /// Returns whether shutdown has stopped accepting new sessions.
    #[must_use]
    pub fn is_shutting_down(&self) -> bool {
        !lock_recover(&self.inner.state).accepting
    }

    /// Clears the rising-edge latch before the UI drains session mailboxes.
    pub fn begin_drain(&self) {
        self.inner.wake_latch.begin_drain();
    }

    /// Clears the wake latch using concise event-loop terminology.
    pub fn clear_wake(&self) {
        self.begin_drain();
    }

    /// Rearms and signals if work remains after a UI drain pass.
    pub fn finish_drain(&self, mailbox_nonempty: bool) -> bool {
        self.inner
            .wake_latch
            .finish_drain_with(mailbox_nonempty, || (self.inner.wake)())
    }

    /// Consumes and clears a pending wake request.
    pub fn take_wake(&self) -> bool {
        self.inner.wake_latch.take_wake()
    }

    /// Reports whether a wake request is currently armed.
    #[must_use]
    pub fn is_wake_pending(&self) -> bool {
        self.inner.wake_latch.is_pending()
    }
}

impl Default for TerminalSessionManager {
    fn default() -> Self {
        Self::headless()
    }
}

impl core::fmt::Debug for TerminalSessionManager {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let state = lock_recover(&self.inner.state);
        formatter
            .debug_struct("TerminalSessionManager")
            .field(
                "open_sessions",
                &state.sessions.values().filter(|entry| entry.open).count(),
            )
            .field("active", &state.active)
            .field("pending_spawns", &state.pending_spawns)
            .field("pending_teardowns", &state.pending_teardowns)
            .finish()
    }
}

impl Drop for TerminalSessionManager {
    fn drop(&mut self) {
        self.inner.shutdown_all();
    }
}
