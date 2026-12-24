// @author kongweiguang
#![deny(unsafe_code)]

//! Decoupled multi-session terminal slot backed by `TerminalSessionManager`.

mod keymap;
mod mirror;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{
    CancellationToken, TerminalConfirmClose, TerminalSession, TerminalSessionId,
    TerminalSessionLifecycle, TerminalSessionManager, TerminalSessionSummary,
};

pub(crate) use self::keymap::encode_terminal_key;
#[cfg(test)]
pub(crate) use self::mirror::MAX_SCROLLBACK_LINES;
pub(crate) use self::mirror::{TermScreenMirror, TerminalScreenView, TerminalTabView};
use crate::fixture::host::AsyncWakeHandle;

/// Maximum input bytes sent directly via `feed_bytes` before switching to chunked paste thread.
const INLINE_PASTE_LIMIT_BYTES: usize = 64 * 1024;

type SharedWakeSlot = Arc<Mutex<Option<AsyncWakeHandle>>>;
type SummaryFingerprint = Vec<(TerminalSessionId, u8, Option<String>)>;

/// Owns independent terminal sessions decoupled from dock visibility and panel reassignment.
#[derive(Debug)]
pub(crate) struct TerminalSlot {
    manager: TerminalSessionManager,
    wake: SharedWakeSlot,
    mirrors: BTreeMap<TerminalSessionId, TermScreenMirror>,
    last_summary_fingerprint: SummaryFingerprint,
    confirm_close: TerminalConfirmClose,
    desired_size: (u16, u16),
    last_synced_resize: Option<(TerminalSessionId, u16, u16)>,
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
        }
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
    ///
    /// Because the manager holds a shared slot, this works both before and after sessions open.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        let mut guard = self.wake.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = Some(wake);
    }

    /// Starts one managed session over the requested transport without closing existing ones.
    pub(crate) fn open(
        &mut self,
        transport: TerminalTransport,
    ) -> Result<TerminalSessionId, String> {
        let (cols, rows) = self.desired_size;
        let id = match transport {
            TerminalTransport::Helper { command } => {
                let id = self.manager.spawn_helper_session_async(command, cols, rows);
                if !id.is_defined() {
                    return Err("terminal manager is not accepting new sessions".to_string());
                }
                id
            }
            TerminalTransport::ConPty { command } => {
                let id = self.manager.spawn_conpty_session_async(command, cols, rows);
                if !id.is_defined() {
                    return Err("terminal manager is not accepting new sessions".to_string());
                }
                id
            }
            TerminalTransport::LoopbackForTests => {
                let session = TerminalSession::loopback_for_tests(cols, rows, Arc::new(|| {}));
                self.manager.insert_session(session)
            }
        };
        let _ = self.manager.set_active_session(id);
        self.mirrors
            .entry(id)
            .or_insert_with(|| TermScreenMirror::new(cols, rows));
        Ok(id)
    }

    /// Opens a default native shell session only when no sessions are currently open.
    pub(crate) fn ensure_default_session(&mut self, command: &str) -> Result<(), String> {
        if self.open_count() > 0 {
            return Ok(());
        }
        #[cfg(windows)]
        let transport = TerminalTransport::ConPty {
            command: command.to_string(),
        };
        #[cfg(not(windows))]
        let transport = TerminalTransport::Helper {
            command: command.to_string(),
        };
        self.open(transport).map(|_| ())
    }

    /// Drains pending `GridDelta` updates for all open sessions into local screen mirrors.
    ///
    /// Returns `true` when any mirrored screen or session lifecycle summary changed. When a delta
    /// skips revisions without requesting a full repaint, requests `request_full_sync()` so the
    /// worker publishes a clean replacement frame on the next tick.
    pub(crate) fn poll_deltas(&mut self) -> bool {
        self.manager.begin_drain();
        let summaries = self.manager.summaries();
        let open_ids: BTreeSet<TerminalSessionId> = summaries
            .iter()
            .filter(|summary| summary.is_open())
            .map(TerminalSessionSummary::id)
            .collect();
        self.mirrors.retain(|id, _| open_ids.contains(id));

        let mut changed = false;
        for summary in &summaries {
            let id = summary.id();
            let Some(delta) = self.manager.take_delta(id) else {
                continue;
            };
            let mirror = self
                .mirrors
                .entry(id)
                .or_insert_with(|| TermScreenMirror::new(delta.meta().cols(), delta.meta().rows()));
            if mirror.apply_delta(&delta) {
                changed = true;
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

        // Do not re-arm immediately; producer frames and full-sync replies wake on rising edges.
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
            self.last_synced_resize = None;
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
        self.manager.active_session_id().map(|id| id.raw())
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

    /// Writes bounded raw terminal bytes to the active session without blocking the UI thread.
    pub(crate) fn write_active_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        let Some(active) = self.manager.active_session_id() else {
            return Err("no active terminal session".to_string());
        };
        let Some(session) = self.manager.session(active) else {
            return Err("active terminal session is starting or unavailable".to_string());
        };
        session
            .feed_bytes(bytes)
            .map_err(|error| format!("terminal write failed: {error}"))
    }

    /// Sends pasted text without blocking the UI thread or dropping data on `WouldBlock`.
    ///
    /// Uses `feed_bytes` for payloads up to `64 KiB` and falls back to a named background thread
    /// running `write_paste_chunked` for larger payloads or temporary queue backpressure.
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
        if text.len() <= INLINE_PASTE_LIMIT_BYTES {
            match session.feed_bytes(text.as_bytes()) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        }
        let _ = std::thread::Builder::new()
            .name("kode-terminal-paste".to_string())
            .spawn(move || {
                let cancellation = CancellationToken::new();
                let _ = session.write_paste_chunked(text.as_bytes(), &cancellation);
            });
    }

    /// Returns the client-side screen mirror for the currently active session, if any.
    pub(crate) fn active_mirror(&self) -> Option<&TermScreenMirror> {
        let active = self.manager.active_session_id()?;
        self.mirrors.get(&active)
    }

    /// Scrolls the active session's independent history mirror without leaking across tabs.
    pub(crate) fn scroll_active(&mut self, delta: i64, visible: usize) -> bool {
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        self.mirrors
            .get_mut(&active)
            .is_some_and(|mirror| mirror.scroll_by(delta, visible))
    }

    /// Builds a bounded screen projection ready for `emit/bottom/terminal.rs`.
    pub(crate) fn screen_view(&self, max_rows: usize) -> TerminalScreenView {
        let summaries = self.manager.summaries();
        let active_id = self.manager.active_session_id();
        let sessions = self
            .sessions_summary()
            .into_iter()
            .map(|(id, label, active)| TerminalTabView { id, label, active })
            .collect();
        let active_summary = active_id
            .and_then(|id| summaries.iter().find(|summary| summary.id() == id))
            .or_else(|| summaries.first());
        let (is_starting, is_exited, has_live_session, failure_reason) =
            active_summary.map_or((false, false, false, None), |summary| {
                match summary.state() {
                    TerminalSessionLifecycle::Starting => (true, false, true, None),
                    TerminalSessionLifecycle::Running | TerminalSessionLifecycle::Uncertain => {
                        (false, false, true, None)
                    }
                    TerminalSessionLifecycle::Exited { .. } => (false, true, false, None),
                    TerminalSessionLifecycle::Failed(reason) => {
                        (false, false, false, Some(reason.clone()))
                    }
                    _ => (false, false, true, None),
                }
            });
        let (lines, cursor) = self.active_mirror().map_or((Vec::new(), None), |mirror| {
            let (slice, cursor) = mirror.visible_lines(mirror.scroll_offset(), max_rows);
            (slice.to_vec(), cursor)
        });
        TerminalScreenView {
            status_label: self.status_label(),
            sessions,
            lines,
            cursor,
            is_starting,
            is_exited,
            has_live_session,
            failure_reason,
        }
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

    /// Returns only sessions whose lifecycle requires B04 close confirmation.
    #[cfg(test)]
    pub(crate) fn running_close_blockers(&self) -> Vec<TerminalSessionSummary> {
        self.confirm_close_blockers(TerminalConfirmClose::Running)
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

    /// Returns a concise, lifecycle-accurate terminal label for UI chrome.
    pub(crate) fn status_label(&self) -> String {
        let summaries = self.manager.summaries();
        if summaries.is_empty() {
            return "Terminal session ready".to_string();
        }
        let mut active = 0_usize;
        let mut exited = 0_usize;
        let mut last_failed: Option<String> = None;
        for summary in &summaries {
            match summary.state() {
                TerminalSessionLifecycle::Starting
                | TerminalSessionLifecycle::Running
                | TerminalSessionLifecycle::Uncertain => active = active.saturating_add(1),
                TerminalSessionLifecycle::Exited { .. } => exited = exited.saturating_add(1),
                TerminalSessionLifecycle::Failed(reason) => {
                    last_failed = Some(reason.clone());
                }
                _ => active = active.saturating_add(1),
            }
        }
        if active > 0 {
            return match active {
                1 => "Terminal · 1 session active".to_string(),
                many => format!("Terminal · {many} sessions active"),
            };
        }
        if let Some(reason) = last_failed {
            return format!("Terminal failed · {reason}");
        }
        if exited > 0 {
            return match exited {
                1 => "Terminal · 1 session exited".to_string(),
                many => format!("Terminal · {many} sessions exited"),
            };
        }
        "Terminal session ready".to_string()
    }
}

/// Extracts a concise tab label stem from a raw shell command or session title.
fn concise_shell_label(raw_title: &str) -> &str {
    let trimmed = raw_title.trim();
    if trimmed.is_empty() {
        return "shell";
    }
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let without_ext = if base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".exe") {
        &base[..base.len() - 4]
    } else {
        base
    };
    if without_ext.eq_ignore_ascii_case("terminal") || without_ext.is_empty() {
        "shell"
    } else {
        without_ext
    }
}

/// Maps session lifecycle to a compact tag for idle poll change detection.
const fn lifecycle_tag(state: &TerminalSessionLifecycle) -> u8 {
    match state {
        TerminalSessionLifecycle::Starting => 1,
        TerminalSessionLifecycle::Running => 2,
        TerminalSessionLifecycle::Exited { .. } => 3,
        TerminalSessionLifecycle::Failed(_) => 4,
        TerminalSessionLifecycle::Uncertain => 5,
        _ => 6,
    }
}

/// Captures optional failure details for lifecycle summary change detection.
fn lifecycle_detail(state: &TerminalSessionLifecycle) -> Option<String> {
    match state {
        TerminalSessionLifecycle::Failed(reason) => Some(reason.clone()),
        TerminalSessionLifecycle::Exited { code } => code.map(|value| value.to_string()),
        _ => None,
    }
}
