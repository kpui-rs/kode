// @author kongweiguang

//! Off-UI transport construction and worker-event publication.

mod teardown;

use super::TerminalSessionManager;
use super::state::{
    ManagerInner, SessionEntry, allocate_id_locked, event_hook, fallback_active_locked,
    lifecycle_from_worker, lock_recover,
};
use super::types::{
    TerminalSessionId, TerminalSessionLifecycle, TerminalSessionMetadata, TerminalWakeNotifier,
};
use crate::session::TerminalSessionEvent;
use crate::{PtyTransport, TerminalSession, TerminalSessionState};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

impl TerminalSessionManager {
    /// Registers a native PTY in `Starting` state and constructs it on a dedicated thread.
    ///
    /// An undefined ID is returned only when shutting down or after the `u64` ID space is exhausted.
    pub fn spawn_session_async(
        &self,
        command: impl Into<String>,
        cols: u16,
        rows: u16,
    ) -> TerminalSessionId {
        let command = command.into();
        let metadata = TerminalSessionMetadata::for_command(&command);
        self.spawn_session_async_with_metadata(command, cols, rows, metadata)
    }

    /// Registers a native PTY with explicit metadata and constructs it off the UI thread.
    pub fn spawn_session_async_with_metadata(
        &self,
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        metadata: TerminalSessionMetadata,
    ) -> TerminalSessionId {
        let command = command.into();
        self.spawn_session_async_with_factory(metadata, move |wake| {
            TerminalSession::spawn_pty(&command, cols, rows, wake)
        })
    }

    /// Registers a single-binary helper session and starts it off the UI thread.
    pub fn spawn_helper_session_async(
        &self,
        command: impl Into<String>,
        cols: u16,
        rows: u16,
    ) -> TerminalSessionId {
        self.spawn_helper_session_in_async(command, cols, rows, None)
    }

    /// Registers a single-binary helper session in an optional working directory off the UI thread.
    pub fn spawn_helper_session_in_async(
        &self,
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        working_dir: Option<PathBuf>,
    ) -> TerminalSessionId {
        let command = command.into();
        let metadata = TerminalSessionMetadata::for_command(&command);
        self.spawn_session_async_with_factory(metadata, move |wake| {
            TerminalSession::spawn_helper_session_in(&command, cols, rows, working_dir, wake)
        })
    }

    /// Registers a Windows ConPTY session and starts it off the UI thread.
    pub fn spawn_conpty_session_async(
        &self,
        command: impl Into<String>,
        cols: u16,
        rows: u16,
    ) -> TerminalSessionId {
        self.spawn_conpty_session_in_async(command, cols, rows, None)
    }

    /// Registers a Windows ConPTY session in an optional working directory off the UI thread.
    pub fn spawn_conpty_session_in_async(
        &self,
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        working_dir: Option<PathBuf>,
    ) -> TerminalSessionId {
        self.spawn_conpty_session_in_with_env_async(command, cols, rows, working_dir, Vec::new())
    }

    /// Registers a Windows ConPTY session with working directory and env overrides off the UI thread.
    pub fn spawn_conpty_session_in_with_env_async(
        &self,
        command: impl Into<String>,
        cols: u16,
        rows: u16,
        working_dir: Option<PathBuf>,
        env: Vec<(String, String)>,
    ) -> TerminalSessionId {
        let command = command.into();
        let metadata = TerminalSessionMetadata::for_command(&command);
        self.spawn_session_async_with_factory(metadata, move |wake| {
            TerminalSession::spawn_conpty_in_with_env(&command, cols, rows, working_dir, env, wake)
        })
    }

    /// Registers an injected transport and starts it off the UI thread.
    pub fn spawn_session_async_with_transport(
        &self,
        cols: u16,
        rows: u16,
        transport: Box<dyn PtyTransport>,
    ) -> TerminalSessionId {
        self.spawn_session_async_with_transport_and_metadata(
            cols,
            rows,
            transport,
            TerminalSessionMetadata::default(),
        )
    }

    /// Registers an injected transport with metadata and starts it off the UI thread.
    pub fn spawn_session_async_with_transport_and_metadata(
        &self,
        cols: u16,
        rows: u16,
        transport: Box<dyn PtyTransport>,
        metadata: TerminalSessionMetadata,
    ) -> TerminalSessionId {
        self.spawn_session_async_with_factory(metadata, move |wake| {
            TerminalSession::spawn_with_transport(cols, rows, transport, wake)
        })
    }

    /// Registers a custom transport factory without running it on the caller thread.
    ///
    /// The factory receives the manager's wake hook, so even the first delta can wake the UI.
    /// An undefined ID is returned when the manager is not accepting new sessions.
    pub fn spawn_session_async_with_factory<F>(
        &self,
        metadata: TerminalSessionMetadata,
        factory: F,
    ) -> TerminalSessionId
    where
        F: FnOnce(TerminalWakeNotifier) -> io::Result<TerminalSession> + Send + 'static,
    {
        self.inner.spawn_async(metadata, factory)
    }
}

impl ManagerInner {
    /// Coalesces every producer through the same rising-edge latch used by the UI drain protocol.
    pub(crate) fn notify_wake(&self) {
        let _ = self.wake_latch.request_wake_with(|| (self.wake)());
    }

    /// Creates a weak callback so a worker cannot keep a dropped manager alive.
    fn wake_handle(self: &Arc<Self>) -> TerminalWakeNotifier {
        let weak = Arc::downgrade(self);
        Arc::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner.notify_wake();
            }
        })
    }

    pub(crate) fn insert_session(
        self: &Arc<Self>,
        session: TerminalSession,
        metadata: TerminalSessionMetadata,
    ) -> TerminalSessionId {
        let id = {
            let mut state = lock_recover(&self.state);
            if !state.accepting {
                drop(state);
                let _ = session.shutdown();
                return TerminalSessionId::default();
            }
            let Some(id) = allocate_id_locked(&mut state) else {
                drop(state);
                let _ = session.shutdown();
                return TerminalSessionId::default();
            };
            state
                .sessions
                .insert(id, SessionEntry::inserted(session.clone(), metadata));
            if state.active.is_none() {
                state.active = Some(id);
            }
            id
        };
        session.set_event_hook(event_hook(self, id));
        let current = session.state();
        if current != TerminalSessionState::Running {
            self.on_session_event(id, TerminalSessionEvent::StateChanged(current));
        }
        self.changed.notify_all();
        self.notify_wake();
        id
    }

    pub(crate) fn spawn_with_transport(
        self: &Arc<Self>,
        cols: u16,
        rows: u16,
        transport: Box<dyn PtyTransport>,
        metadata: TerminalSessionMetadata,
    ) -> io::Result<TerminalSessionId> {
        let session =
            TerminalSession::spawn_with_transport(cols, rows, transport, self.wake_handle())?;
        let id = self.insert_session(session, metadata);
        if id.is_defined() {
            Ok(id)
        } else {
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "terminal manager is shutting down",
            ))
        }
    }

    /// Reserves `Starting` before handing the factory to a named thread; completion uses weak ownership.
    fn spawn_async<F>(
        self: &Arc<Self>,
        metadata: TerminalSessionMetadata,
        factory: F,
    ) -> TerminalSessionId
    where
        F: FnOnce(TerminalWakeNotifier) -> io::Result<TerminalSession> + Send + 'static,
    {
        let id = {
            let mut state = lock_recover(&self.state);
            if !state.accepting {
                return TerminalSessionId::default();
            }
            let Some(id) = allocate_id_locked(&mut state) else {
                return TerminalSessionId::default();
            };
            state.sessions.insert(id, SessionEntry::starting(metadata));
            state.pending_spawns = state.pending_spawns.saturating_add(1);
            if state.active.is_none() {
                state.active = Some(id);
            }
            id
        };
        let completion_weak = Arc::downgrade(self);
        let thread_weak = Arc::downgrade(self);
        let wake = self.wake_handle();
        let spawned = thread::Builder::new()
            .name(format!("kode-terminal-spawn-{}", id.raw()))
            .spawn(move || {
                let result = factory(wake);
                if let Some(inner) = completion_weak.upgrade() {
                    inner.finish_spawn(id, result);
                } else if let Ok(session) = result {
                    let _ = session.shutdown();
                }
            });
        if let Err(error) = spawned
            && let Some(inner) = thread_weak.upgrade()
        {
            inner.finish_spawn(id, Err(error));
        }
        id
    }

    /// Reconciles startup with close requests that arrived while transport initialization was blocked.
    fn finish_spawn(self: &Arc<Self>, id: TerminalSessionId, result: io::Result<TerminalSession>) {
        let mut install = None;
        let mut reap = None;
        let mut fell_back = false;
        {
            let mut state = lock_recover(&self.state);
            state.pending_spawns = state.pending_spawns.saturating_sub(1);
            let accepting = state.accepting;
            let Some(entry) = state.sessions.get_mut(&id) else {
                drop(state);
                if let Ok(session) = result {
                    let _ = session.shutdown();
                }
                return;
            };
            entry.spawn_pending = false;
            match result {
                Err(error) => {
                    entry.lifecycle = TerminalSessionLifecycle::Failed(error.to_string());
                    entry.session = None;
                    if entry.close_requested || !accepting {
                        entry.open = false;
                        entry.close_requested = false;
                        state.completed_teardowns.push_back(id);
                        fell_back = state.active == Some(id);
                    }
                }
                Ok(session) => {
                    if entry.close_requested || !accepting {
                        entry.lifecycle = TerminalSessionLifecycle::Uncertain;
                        entry.close_requested = true;
                        entry.session = None;
                        state.pending_teardowns = state.pending_teardowns.saturating_add(1);
                        fell_back |= state.active == Some(id);
                        reap = Some(session);
                    } else {
                        entry.lifecycle = lifecycle_from_worker(session.state());
                        entry.session = Some(session.clone());
                        install = Some(session);
                    }
                }
            }
        }
        if fell_back {
            let mut state = lock_recover(&self.state);
            if state.active == Some(id) {
                fallback_active_locked(&mut state, id);
            }
        }
        if let Some(session) = reap {
            self.send_reserved_teardown(id, session);
        }
        if let Some(session) = install {
            session.set_event_hook(event_hook(self, id));
            let current = session.state();
            if current != TerminalSessionState::Running {
                self.on_session_event(id, TerminalSessionEvent::StateChanged(current));
            }
        }
        self.changed.notify_all();
        self.notify_wake();
    }

    /// Publishes worker events without holding the manager lock during the external wake callback.
    pub(crate) fn on_session_event(&self, id: TerminalSessionId, event: TerminalSessionEvent) {
        match event {
            TerminalSessionEvent::DeltaPublished => self.notify_wake(),
            TerminalSessionEvent::StateChanged(worker_state) => {
                let mut state = lock_recover(&self.state);
                let Some(entry) = state.sessions.get_mut(&id) else {
                    drop(state);
                    self.notify_wake();
                    return;
                };
                if entry.close_requested || !entry.open {
                    drop(state);
                    self.notify_wake();
                    return;
                }
                entry.lifecycle = lifecycle_from_worker(worker_state);
                drop(state);
                self.changed.notify_all();
                self.notify_wake();
            }
        }
    }
}
