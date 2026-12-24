// @author kongweiguang

//! Internal ownership records and pure state-transition helpers for the session manager.

use super::types::{
    TerminalSessionId, TerminalSessionLifecycle, TerminalSessionMetadata, TerminalSessionSummary,
    TerminalViewAttachment, TerminalWakeNotifier,
};
use crate::session::{TerminalEventHook, TerminalSessionEvent};
use crate::{TerminalSession, TerminalSessionState};
use kpui::platform::CoalescedWaker;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

pub(crate) struct ManagerInner {
    pub(crate) state: Mutex<ManagerState>,
    pub(crate) changed: Condvar,
    pub(crate) wake: TerminalWakeNotifier,
    pub(crate) wake_latch: CoalescedWaker,
    pub(crate) reaper_sender: Sender<ReaperCommand>,
    pub(crate) reaper_join: Mutex<Option<JoinHandle<()>>>,
}

pub(crate) enum ReaperCommand {
    Teardown {
        id: TerminalSessionId,
        session: TerminalSession,
    },
    /// Stops the reaper after all previously queued teardown records are drained.
    Stop,
}

pub(crate) struct ManagerState {
    pub(crate) sessions: BTreeMap<TerminalSessionId, SessionEntry>,
    pub(crate) active: Option<TerminalSessionId>,
    pub(crate) next_id: u64,
    pub(crate) accepting: bool,
    pub(crate) pending_spawns: usize,
    pub(crate) pending_teardowns: usize,
    pub(crate) completed_teardowns: VecDeque<TerminalSessionId>,
    pub(crate) reaper_stop_requested: bool,
    pub(crate) reaper_finished: bool,
}

pub(crate) struct SessionEntry {
    pub(crate) metadata: TerminalSessionMetadata,
    pub(crate) lifecycle: TerminalSessionLifecycle,
    pub(crate) session: Option<TerminalSession>,
    pub(crate) view: TerminalViewAttachment,
    pub(crate) open: bool,
    pub(crate) close_requested: bool,
    pub(crate) spawn_pending: bool,
}

pub(crate) struct ClosePlan {
    pub(crate) session: Option<TerminalSession>,
    pub(crate) found: bool,
}

impl SessionEntry {
    /// Creates an owned starting entry without inventing a transport handle.
    pub(crate) fn starting(metadata: TerminalSessionMetadata) -> Self {
        Self {
            metadata,
            lifecycle: TerminalSessionLifecycle::Starting,
            session: None,
            view: TerminalViewAttachment::default(),
            open: true,
            close_requested: false,
            spawn_pending: true,
        }
    }

    /// Captures the worker's current state while transferring one manager-owned handle.
    pub(crate) fn inserted(session: TerminalSession, metadata: TerminalSessionMetadata) -> Self {
        let lifecycle = lifecycle_from_worker(session.state());
        Self {
            metadata,
            lifecycle,
            session: Some(session),
            view: TerminalViewAttachment::default(),
            open: true,
            close_requested: false,
            spawn_pending: false,
        }
    }

    /// Projects only immutable metadata; no session handle is cloned into the snapshot.
    pub(crate) fn summary(&self, id: TerminalSessionId) -> TerminalSessionSummary {
        TerminalSessionSummary {
            id,
            metadata: self.metadata.clone(),
            lifecycle: self.lifecycle.clone(),
            view: self.view.clone(),
            open: self.open,
        }
    }
}

/// Recovers the state after poisoning so a caller panic cannot strand terminal processes.
pub(crate) fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Maps the existing worker ABI into the richer manager lifecycle without changing that ABI.
pub(crate) fn lifecycle_from_worker(state: TerminalSessionState) -> TerminalSessionLifecycle {
    match state {
        TerminalSessionState::Running => TerminalSessionLifecycle::Running,
        TerminalSessionState::Exited => TerminalSessionLifecycle::Exited { code: None },
        TerminalSessionState::Faulted => {
            TerminalSessionLifecycle::Failed("terminal transport faulted".to_owned())
        }
    }
}

/// Allocates non-zero IDs monotonically and retires the allocator instead of wrapping at `u64::MAX`.
pub(crate) fn allocate_id_locked(state: &mut ManagerState) -> Option<TerminalSessionId> {
    let raw = state.next_id;
    if raw == 0 {
        return None;
    }
    state.next_id = raw.checked_add(1).unwrap_or(0);
    Some(TerminalSessionId::new(raw))
}

/// Chooses the lowest eligible ID so active-session fallback is deterministic across threads.
pub(crate) fn fallback_active_locked(state: &mut ManagerState, excluded: TerminalSessionId) {
    let fallback = state
        .sessions
        .iter()
        .find(|(id, entry)| **id != excluded && entry.open && !entry.close_requested)
        .map(|(id, _)| *id);
    state.active = fallback;
}

/// Uses a weak manager reference to avoid a session/worker/manager ownership cycle.
pub(crate) fn event_hook(inner: &Arc<ManagerInner>, id: TerminalSessionId) -> TerminalEventHook {
    let weak = Arc::downgrade(inner);
    Arc::new(move |event: TerminalSessionEvent| {
        if let Some(inner) = weak.upgrade() {
            inner.on_session_event(id, event);
        }
    })
}
