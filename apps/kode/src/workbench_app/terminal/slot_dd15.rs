// @author kongweiguang
#![deny(unsafe_code)]

//! DD-15 `TerminalSlot` operations for `terminal.env`, inline tab rename, close/paste confirms.

use std::sync::PoisonError;

use kode_terminal::TerminalSessionId;

use super::TerminalSlot;
use super::dialogs::{
    PendingCloseConfirm, PendingMultilinePaste, TerminalRenameState, should_confirm_close,
};
use super::env_config::parse_terminal_env_jsonc;
use super::shell_selector::concise_shell_label;

impl TerminalSlot {
    /// Parses and applies `"terminal.env"` overrides from live JSONC settings text.
    pub(crate) fn apply_env_from_jsonc(&mut self, jsonc_source: &str) {
        self.custom_env = parse_terminal_env_jsonc(jsonc_source);
    }

    /// Returns the currently configured validated `terminal.env` overrides.
    #[cfg(test)]
    pub(crate) const fn custom_env(&self) -> &std::collections::BTreeMap<String, String> {
        &self.custom_env
    }

    /// Opens inline tab rename for `id` with its current displayed title pre-selected.
    pub(crate) fn begin_rename_session(&mut self, id: TerminalSessionId) -> bool {
        let Some((_, current, _)) = self
            .sessions_summary()
            .into_iter()
            .find(|(sid, _, _)| *sid == id)
        else {
            return false;
        };
        self.rename = Some(TerminalRenameState::open(id, &current));
        self.delta_gen = self.delta_gen.saturating_add(1);
        true
    }

    /// Opens inline tab rename for the currently active session, if any.
    pub(crate) fn begin_rename_active(&mut self) -> bool {
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        self.begin_rename_session(active)
    }

    /// Returns active inline rename state, if a tab is currently being renamed.
    pub(crate) const fn rename_state(&self) -> Option<&TerminalRenameState> {
        self.rename.as_ref()
    }

    /// Inserts text into the active tab rename input (replacing pre-selected text first).
    pub(crate) fn rename_insert_text(&mut self, text: &str) -> bool {
        let changed = self.rename.as_mut().is_some_and(|r| r.insert_text(text));
        if changed {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
        changed
    }

    /// Deletes backward inside the active tab rename input.
    pub(crate) fn rename_backspace(&mut self) -> bool {
        let changed = self
            .rename
            .as_mut()
            .is_some_and(TerminalRenameState::backspace);
        if changed {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
        changed
    }

    /// Deletes forward inside the active tab rename input.
    pub(crate) fn rename_delete(&mut self) -> bool {
        let changed = self.rename.as_mut().is_some_and(TerminalRenameState::delete);
        if changed {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
        changed
    }

    /// Moves the rename input caret left.
    pub(crate) fn rename_move_left(&mut self) -> bool {
        let Some(r) = self.rename.as_mut() else {
            return false;
        };
        r.move_left();
        self.delta_gen = self.delta_gen.saturating_add(1);
        true
    }

    /// Moves the rename input caret right.
    pub(crate) fn rename_move_right(&mut self) -> bool {
        let Some(r) = self.rename.as_mut() else {
            return false;
        };
        r.move_right();
        self.delta_gen = self.delta_gen.saturating_add(1);
        true
    }

    /// Moves the rename input caret to start.
    pub(crate) fn rename_move_home(&mut self) -> bool {
        let Some(r) = self.rename.as_mut() else {
            return false;
        };
        r.move_home();
        self.delta_gen = self.delta_gen.saturating_add(1);
        true
    }

    /// Moves the rename input caret to end.
    pub(crate) fn rename_move_end(&mut self) -> bool {
        let Some(r) = self.rename.as_mut() else {
            return false;
        };
        r.move_end();
        self.delta_gen = self.delta_gen.saturating_add(1);
        true
    }

    /// Re-selects the full text inside the active rename input.
    pub(crate) fn rename_select_all(&mut self) -> bool {
        let Some(r) = self.rename.as_mut() else {
            return false;
        };
        r.select_all_text();
        self.delta_gen = self.delta_gen.saturating_add(1);
        true
    }

    /// Commits inline tab rename; empty/whitespace input restores the default shell tab label.
    pub(crate) fn commit_rename(&mut self) -> Option<(TerminalSessionId, Option<String>)> {
        let rename = self.rename.take()?;
        let (id, custom) = rename.commit();
        self.set_custom_title(id, custom.clone());
        self.delta_gen = self.delta_gen.saturating_add(1);
        Some((id, custom))
    }

    /// Cancels inline tab rename without altering the session title.
    pub(crate) fn cancel_rename(&mut self) -> bool {
        let canceled = self.rename.take().is_some();
        if canceled {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
        canceled
    }

    /// Sets or clears a session's persistent custom tab title override.
    pub(crate) fn set_custom_title(&mut self, id: TerminalSessionId, title: Option<String>) {
        match title {
            Some(t) if !t.trim().is_empty() => {
                self.custom_titles.insert(id, t.trim().to_owned());
            }
            _ => {
                self.custom_titles.remove(&id);
            }
        }
    }

    /// Requests closing `id`, opening a confirmation modal when required by `confirm_close`.
    ///
    /// Returns `true` when the session was closed immediately, or `false` when deferred.
    pub(crate) fn request_close_session(&mut self, id: TerminalSessionId) -> bool {
        let has_child = self.manager.has_foreground_child(id);
        if should_confirm_close(self.confirm_close, has_child) {
            let label = self
                .sessions_summary()
                .into_iter()
                .find(|(sid, _, _)| *sid == id)
                .map_or_else(
                    || {
                        self.manager.summary(id).map_or_else(
                            || format!("shell {}", id.raw()),
                            |s| concise_shell_label(s.title()).to_owned(),
                        )
                    },
                    |(_, l, _)| l,
                );
            self.pending_close = Some(PendingCloseConfirm::new(id, label, has_child));
            return false;
        }
        self.close_session(id)
    }

    /// Requests closing the currently active session under `confirm_close`.
    pub(crate) fn request_close_active(&mut self) -> bool {
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        self.request_close_session(active)
    }

    /// Confirms and executes the pending per-tab close operation.
    pub(crate) fn confirm_pending_close(&mut self) -> bool {
        let Some(pending) = self.pending_close.take() else {
            return false;
        };
        self.close_session(pending.session_id)
    }

    /// Cancels the pending per-tab close confirmation, keeping the session alive.
    pub(crate) fn cancel_pending_close(&mut self) -> bool {
        self.pending_close.take().is_some()
    }

    /// Toggles default keyboard focus between `Cancel` (safe default) and `Close`.
    pub(crate) fn toggle_pending_close_focus(&mut self) -> Option<bool> {
        let pending = self.pending_close.as_mut()?;
        pending.focus_cancel = !pending.focus_cancel;
        Some(pending.focus_cancel)
    }

    /// Returns the currently pending per-tab close confirmation, if any.
    pub(crate) const fn pending_close(&self) -> Option<&PendingCloseConfirm> {
        self.pending_close.as_ref()
    }

    /// Returns whether `id` is still alive in the terminal manager.
    #[cfg(test)]
    pub(crate) fn has_session(&self, id: TerminalSessionId) -> bool {
        self.manager.summary(id).is_some()
    }

    /// Returns a cloned snapshot of any pending multiline paste confirmation modal.
    pub(crate) fn pending_paste(&self) -> Option<PendingMultilinePaste> {
        self.pending_paste
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Toggles the "Don't ask again for this session" flag on the pending paste confirmation.
    pub(crate) fn toggle_pending_paste_suppress(&self) -> Option<bool> {
        let mut guard = self
            .pending_paste
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let pending = guard.as_mut()?;
        pending.suppress_for_session = !pending.suppress_for_session;
        Some(pending.suppress_for_session)
    }

    /// Confirms the pending multiline paste and dispatches it immediately to its target session.
    pub(crate) fn confirm_pending_paste(&self) -> bool {
        let pending = self
            .pending_paste
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(pending) = pending else {
            return false;
        };
        if pending.suppress_for_session {
            self.paste_confirm_suppressed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(pending.session_id);
        }
        self.dispatch_paste_to_session(pending.session_id, pending.text);
        true
    }

    /// Cancels and discards the pending multiline paste payload.
    pub(crate) fn cancel_pending_paste(&self) -> bool {
        self.pending_paste
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some()
    }

    /// Reports whether multiline paste confirmation has been muted for `id`.
    pub(crate) fn is_paste_confirm_suppressed(&self, id: TerminalSessionId) -> bool {
        self.paste_confirm_suppressed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&id)
    }
}
