// @author kongweiguang
#![deny(unsafe_code)]

//! Decoupled multi-session terminal slot backed by `TerminalSessionManager`.

mod cwd_actions;
pub(crate) mod find;
mod keymap;
pub(crate) mod layout_state;
pub(crate) mod links;
mod mirror;
pub(crate) mod palette;
mod selection;
pub(crate) mod shell_escape;
mod shell_selector;
mod slot_extras;
mod slot_ops;
mod style_runs;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_wp_g1;
pub(crate) mod truecolor;
mod view_types;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{
    CancellationToken, TerminalConfirmClose, TerminalSession, TerminalSessionId,
    TerminalSessionLifecycle, TerminalSessionManager, TerminalSessionSummary,
};

pub(crate) use self::keymap::{TerminalShortcut, classify_terminal_shortcut, encode_terminal_key};
#[cfg(test)]
pub(crate) use self::mirror::MAX_SCROLLBACK_LINES;
pub(crate) use self::mirror::{TermScreenMirror, TerminalScreenView, TerminalTabView}; pub(crate) use self::view_types::TerminalSplitPaneView;
pub(crate) use self::palette::{AnsiPalette, BG_DEFAULT};
#[cfg(test)]
pub(crate) use self::selection::TermPos;
pub(crate) use self::selection::{TerminalSelection, byte_offset_to_cell_col, cluster_cell_width};
use self::shell_selector::{
    ShellProfile, available_shell_profiles, concise_shell_label, lifecycle_detail, lifecycle_tag,
    native_transport_for_command, resolve_spawn_cwd,
};
pub(crate) use self::style_runs::AnsiStyleRun;
use crate::fixture::host::AsyncWakeHandle;

/// Maximum input bytes sent directly via `feed_bytes` before switching to chunked paste thread.
const INLINE_PASTE_LIMIT_BYTES: usize = 64 * 1024;

type SharedWakeSlot = Arc<Mutex<Option<AsyncWakeHandle>>>;
type SummaryFingerprint = Vec<(TerminalSessionId, u8, Option<String>)>;

/// Owns independent terminal sessions decoupled from dock visibility and panel reassignment.
#[derive(Debug)]
pub(crate) struct TerminalSlot {
    pub(self) manager: TerminalSessionManager,
    wake: SharedWakeSlot,
    pub(self) mirrors: BTreeMap<TerminalSessionId, TermScreenMirror>,
    last_summary_fingerprint: SummaryFingerprint,
    confirm_close: TerminalConfirmClose,
    desired_size: (u16, u16),
    last_synced_resize: Option<(TerminalSessionId, u16, u16)>,
    workspace_root: Option<PathBuf>,
    workspace_gen: u64,
    session_cwds: BTreeMap<TerminalSessionId, PathBuf>,
    active_shell_command: Option<String>,
    pub(self) selection: TerminalSelection,
    pub(self) selection_session: Option<TerminalSessionId>,
    pub(self) snap_pending_session: AtomicU64,
    pub(self) extras: layout_state::TerminalExtras,
}

impl TerminalSlot {
    /// Starts with zero open sessions until the user opens one explicitly.
    pub(crate) fn new() -> Self {
        let wake: SharedWakeSlot = Arc::new(Mutex::new(None));
        let wake_clone = Arc::clone(&wake);
        let notifier = Arc::new(move || {
            let guard = wake_clone.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(handle) = guard.as_ref() {
                handle.notify();
            }
        });
        Self {
            manager: TerminalSessionManager::new(notifier),
            wake,
            mirrors: BTreeMap::new(),
            last_summary_fingerprint: Vec::new(),
            confirm_close: TerminalConfirmClose::Running,
            desired_size: (80, 24),
            last_synced_resize: None,
            workspace_root: None,
            workspace_gen: 0,
            session_cwds: BTreeMap::new(),
            active_shell_command: None,
            selection: TerminalSelection::new(),
            selection_session: None,
            snap_pending_session: AtomicU64::new(0),
            extras: layout_state::TerminalExtras::default(),
        }
    }

    /// Updates the live workspace root and generation fence used for new terminal spawns.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Integration Owner in workspace.rs")
    )]
    pub(crate) fn set_workspace_root(&mut self, root: Option<PathBuf>, workspace_gen: u64) {
        if workspace_gen >= self.workspace_gen {
            self.workspace_root = root;
            self.workspace_gen = workspace_gen;
        }
    }

    /// Returns the current workspace generation fence.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Integration Owner in workspace.rs")
    )]
    pub(crate) const fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    /// Updates the close-confirmation policy applied during window close negotiation.
    pub(crate) fn set_confirm_close(&mut self, policy: TerminalConfirmClose) {
        self.confirm_close = policy;
    }

    /// Returns sessions requiring close confirmation under the live user policy.
    pub(crate) fn active_close_blockers(&self) -> Vec<TerminalSessionSummary> {
        self.confirm_close_blockers(self.confirm_close)
    }

    /// Installs or replaces the host wake handle so PTY output interrupts idle event waits.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        let mut guard = self.wake.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = Some(wake);
    }

    /// Lists available interactive shells discovered on the current host.
    pub(crate) fn available_shells(&self) -> Vec<ShellProfile> {
        available_shell_profiles()
    }

    /// Starts one managed session using the currently configured workspace root, if any.
    pub(crate) fn open(
        &mut self,
        transport: TerminalTransport,
    ) -> Result<TerminalSessionId, String> {
        let root = self.workspace_root.clone();
        let workspace_gen = self.workspace_gen;
        self.open_in(transport, root.as_deref(), workspace_gen)
    }

    /// Starts one managed session in `workspace_root`, fenced by `workspace_gen`.
    ///
    /// Invalid or deleted workspace directories safely fall back to `None` (OS default). Stale
    /// `workspace_gen` requests are rejected without spawning a process.
    pub(crate) fn open_in(
        &mut self,
        transport: TerminalTransport,
        workspace_root: Option<&Path>,
        workspace_gen: u64,
    ) -> Result<TerminalSessionId, String> {
        let Some(resolved) = resolve_spawn_cwd(workspace_root, workspace_gen, self.workspace_gen)
        else {
            return Err("stale workspace generation for terminal spawn".to_string());
        };
        let working_dir = resolved.working_dir;
        let recorded_cwd = working_dir.clone();
        let (cols, rows) = self.desired_size;
        let id = match transport {
            TerminalTransport::Helper { command } => ensure_defined_id(
                self.manager.spawn_helper_session_in_async(command, cols, rows, working_dir),
            )?,
            TerminalTransport::ConPty { command } => ensure_defined_id(
                self.manager.spawn_conpty_session_in_async(command, cols, rows, working_dir),
            )?,
            TerminalTransport::LoopbackForTests => {
                let session = TerminalSession::loopback_for_tests(cols, rows, Arc::new(|| {}));
                self.manager.insert_session(session)
            }
        };
        let _ = self.manager.set_active_session(id);
        if let Some(dir) = recorded_cwd {
            self.session_cwds.insert(id, dir);
        }
        self.mirrors
            .entry(id)
            .or_insert_with(|| TermScreenMirror::new(cols, rows));
        Ok(id)
    }

    /// Opens a default native shell session only when no sessions are currently open.
    #[cfg(test)]
    pub(crate) fn ensure_default_session(&mut self, command: &str) -> Result<(), String> {
        let root = self.workspace_root.clone();
        let workspace_gen = self.workspace_gen;
        self.ensure_default_session_in(command, root.as_deref(), workspace_gen)
    }

    /// Opens a default native shell session in `workspace_root` when no sessions are open.
    pub(crate) fn ensure_default_session_in(
        &mut self,
        command: &str,
        workspace_root: Option<&Path>,
        workspace_gen: u64,
    ) -> Result<(), String> {
        if self.open_count() > 0 {
            return Ok(());
        }
        self.active_shell_command = Some(command.to_string());
        let transport = native_transport_for_command(command);
        self.open_in(transport, workspace_root, workspace_gen).map(|_| ())
    }

    /// Opens a new session running the requested shell command in the current workspace root.
    pub(crate) fn open_shell(&mut self, command: &str) -> Result<TerminalSessionId, String> {
        self.active_shell_command = Some(command.to_string());
        self.open(native_transport_for_command(command))
    }

    /// Switches the preferred shell profile and opens a fresh session using it.
    pub(crate) fn switch_shell_profile(
        &mut self,
        command: &str,
    ) -> Result<TerminalSessionId, String> {
        self.open_shell(command)
    }

    /// Drains pending `GridDelta` updates for all open sessions into local screen mirrors.
    pub(crate) fn poll_deltas(&mut self) -> bool {
        let mut changed = self.poll_debounced_resize(std::time::Instant::now());
        self.manager.begin_drain();
        changed |= self.flush_pending_snap();
        let summaries = self.manager.summaries();
        let open_ids: BTreeSet<TerminalSessionId> = summaries
            .iter()
            .filter(|summary| summary.is_open())
            .map(TerminalSessionSummary::id)
            .collect();
        self.mirrors.retain(|id, _| open_ids.contains(id));
        if self
            .selection_session
            .is_some_and(|id| !open_ids.contains(&id))
        {
            self.selection.clear();
            self.selection_session = None;
        }

        let active_id = self.manager.active_session_id();
        for summary in &summaries {
            let id = summary.id();
            let Some(delta) = self.manager.take_delta(id) else {
                continue;
            };
            let mirror = self
                .mirrors
                .entry(id)
                .or_insert_with(|| TermScreenMirror::new(delta.meta().cols(), delta.meta().rows()));
            let outcome = mirror.apply_delta_with_invalidation(&delta);
            if outcome.applied {
                changed = true;
                if outcome.invalidate_selection
                    && (self.selection_session == Some(id) || active_id == Some(id))
                {
                    self.selection.clear();
                    self.selection_session = None;
                }
            } else if let Some(session) = self.manager.session(id) {
                let _ = session.request_full_sync();
            }
        }

        let fingerprint: SummaryFingerprint = summaries
            .iter()
            .map(|summary| {
                (
                    summary.id(),
                    lifecycle_tag(summary.state()),
                    lifecycle_detail(summary.state()),
                )
            })
            .collect();
        if fingerprint != self.last_summary_fingerprint {
            for (id, tag, _) in &fingerprint {
                if *tag == 2
                    && !self
                        .last_summary_fingerprint
                        .iter()
                        .any(|(old_id, old_tag, _)| old_id == id && *old_tag == 2)
                    && let Some(session) = self.manager.session(*id)
                {
                    let _ = session.resize(self.desired_size.0, self.desired_size.1);
                }
            }
            self.last_summary_fingerprint = fingerprint;
            changed = true;
        }

        self.manager.finish_drain(false);
        changed
    }

    /// Closes the currently active managed session and releases its worker resources.
    pub(crate) fn close_active(&mut self) -> bool {
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        let closed = self.manager.close_session(active).is_ok();
        if closed {
            self.mirrors.remove(&active);
            self.session_cwds.remove(&active);
            self.last_synced_resize = None;
            if let Some(next_leaf) = self.extras.split_tree.as_mut().and_then(|t| t.remove_leaf(active)) {
                let _ = self.manager.set_active_session(next_leaf);
            } else {
                self.extras.split_tree = None;
            }
            if self.selection_session == Some(active) {
                self.selection.clear();
                self.selection_session = None;
            }
            if let Some(next_id) = self.manager.active_session_id()
                && let Some(session) = self.manager.session(next_id)
                && session
                    .resize(self.desired_size.0, self.desired_size.1)
                    .is_ok()
            {
                self.last_synced_resize = Some((next_id, self.desired_size.0, self.desired_size.1));
            }
        }
        closed
    }

    /// Detaches view attachment metadata without touching any live session process.
    pub(crate) fn detach_active_view(&self) {
        if let Some(active) = self.manager.active_session_id() {
            let _ = self.manager.detach_view(active);
        }
    }

    /// Returns concise tab descriptors `(id, label, is_active)` for open sessions only.
    pub(crate) fn sessions_summary(&self) -> Vec<(TerminalSessionId, String, bool)> {
        let active = self.manager.active_session_id();
        self.manager
            .summaries()
            .into_iter()
            .filter(TerminalSessionSummary::is_open)
            .enumerate()
            .map(|(index, summary)| {
                let short = concise_shell_label(summary.title());
                let label = format!("{short} {}", index + 1);
                (summary.id(), label, active == Some(summary.id()))
            })
            .collect()
    }

    /// Returns the raw active session identity, if any session is currently selected.
    pub(crate) fn active_session_raw(&self) -> Option<u64> {
        self.manager.active_session_id().map(TerminalSessionId::raw)
    }

    /// Selects the active terminal session and syncs it to the current drawer dimensions.
    pub(crate) fn switch_session(&self, id: TerminalSessionId) -> bool {
        let switched = self.manager.set_active_session(id);
        if switched && let Some(session) = self.manager.session(id) {
            let _ = session.resize(self.desired_size.0, self.desired_size.1);
        }
        switched
    }

    /// Persists desired drawer dimensions and resizes the active PTY only when changed.
    pub(crate) fn resize_active(&mut self, cols: u16, rows: u16) {
        let next = (cols.max(1), rows.max(1));
        self.desired_size = next;
        let Some(active) = self.manager.active_session_id() else {
            return;
        };
        if self.last_synced_resize == Some((active, next.0, next.1)) {
            return;
        }
        if let Some(session) = self.manager.session(active)
            && session.resize(next.0, next.1).is_ok()
        {
            self.last_synced_resize = Some((active, next.0, next.1));
        }
    }

    /// Writes raw terminal bytes and marks the active session to snap scrollback to live bottom.
    pub(crate) fn write_active_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        let Some(active) = self.manager.active_session_id() else {
            return Err("no active terminal session".to_string());
        };
        let Some(session) = self.manager.session(active) else {
            return Err("active terminal session is starting or unavailable".to_string());
        };
        session
            .feed_bytes(bytes)
            .map_err(|error| format!("terminal write failed: {error}"))?;
        self.snap_pending_session
            .store(active.raw(), Ordering::Release);
        Ok(())
    }

    /// Sends pasted text asynchronously, honoring `DEC ?2004h` bracketed-paste framing,
    /// and marks the active session to snap to live bottom.
    pub(crate) fn paste_active_async(&self, text: String) {
        if text.is_empty() {
            return;
        }
        let Some(active) = self.manager.active_session_id() else {
            return;
        };
        let Some(session) = self.manager.session(active) else {
            return;
        };
        let bracketed = self
            .mirrors
            .get(&active)
            .is_some_and(TermScreenMirror::is_bracketed_paste);
        let payload = kode_terminal::encode_paste(&text, bracketed);
        self.snap_pending_session
            .store(active.raw(), Ordering::Release);
        if payload.len() <= INLINE_PASTE_LIMIT_BYTES {
            match session.feed_bytes(&payload) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        }
        let _ = std::thread::Builder::new()
            .name("kode-terminal-paste".to_string())
            .spawn(move || {
                let cancellation = CancellationToken::new();
                let _ = session.write_paste_chunked(&payload, &cancellation);
            });
    }

    /// Returns the number of open managed sessions, including starting ones.
    pub(crate) fn open_count(&self) -> usize {
        self.manager.open_session_count()
    }

    /// Returns sessions whose lifecycle requires close confirmation under `policy`.
    pub(crate) fn confirm_close_blockers(
        &self,
        policy: TerminalConfirmClose,
    ) -> Vec<TerminalSessionSummary> {
        self.manager.sessions_requiring_close_confirmation(policy)
    }

    /// Reports the latest failed-session reason, if any open session failed to start or run.
    pub(crate) fn latest_failure(&self) -> Option<String> {
        self.manager
            .summaries()
            .into_iter()
            .rev()
            .find_map(|summary| match summary.state() {
                TerminalSessionLifecycle::Failed(reason) => Some(reason.clone()),
                _ => None,
            })
    }

    /// Reports whether at least one managed session is still open.
    pub(crate) fn is_open(&self) -> bool {
        self.open_count() > 0
    }

    /// Returns only sessions whose lifecycle requires B04 close confirmation.
    #[cfg(test)]
    pub(crate) fn running_close_blockers(&self) -> Vec<TerminalSessionSummary> {
        self.confirm_close_blockers(TerminalConfirmClose::Running)
    }

    /// Reports whether any managed session is still starting asynchronously.
    #[cfg(test)]
    pub(crate) fn has_starting(&self) -> bool {
        self.manager
            .summaries()
            .iter()
            .any(|s| matches!(s.state(), TerminalSessionLifecycle::Starting))
    }

    /// Exposes the underlying manager for deterministic lifecycle acceptance tests.
    #[cfg(test)]
    pub(crate) const fn manager(&self) -> &TerminalSessionManager {
        &self.manager
    }
}
fn ensure_defined_id(id: TerminalSessionId) -> Result<TerminalSessionId, String> {
    id.is_defined()
        .then_some(id)
        .ok_or_else(|| "terminal manager is not accepting new sessions".to_string())
}
