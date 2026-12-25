// @author kongweiguang
#![deny(unsafe_code)]

//! Selection, scrollback snap/clear, context-menu, and view projection methods for `TerminalSlot`.

use std::sync::atomic::Ordering;

use kode_terminal::{TerminalSessionId, TerminalSessionLifecycle};
use kpui::prelude::CaptureRequest;

use super::TerminalSlot;
use super::mirror::{TermScreenMirror, TerminalScreenView, TerminalTabView};
use super::selection::{TermPos, TerminalSelection};
use super::shell_selector::{
    TerminalContextMenuItem, TerminalMenuState, build_context_menu_items, format_terminal_status,
};

impl TerminalSlot {
    /// Snaps the active session mirror back to bottom output immediately.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn snap_active_to_bottom(&mut self) -> bool {
        self.snap_pending_session.store(0, Ordering::Release);
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        self.mirrors
            .get_mut(&active)
            .is_some_and(TermScreenMirror::snap_to_bottom)
    }

    /// Clears retained scrollback and any active mouse selection on the active session.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn clear_active_scrollback(&mut self) -> bool {
        self.snap_pending_session.store(0, Ordering::Release);
        let had_selection = self.selection.is_active();
        let sel_cleared = self.selection.clear() != CaptureRequest::Keep || had_selection;
        self.selection_session = None;
        let Some(active) = self.manager.active_session_id() else {
            return sel_cleared;
        };
        let mirror_cleared = self
            .mirrors
            .get_mut(&active)
            .is_some_and(TermScreenMirror::clear_scrollback);
        mirror_cleared || sel_cleared
    }

    /// Returns the active selection only when it belongs to the currently selected session.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "wired by Wave 7B Integration Owner in emit/bottom.rs"
        )
    )]
    pub(crate) fn active_selection(&self) -> Option<&TerminalSelection> {
        let active = self.manager.active_session_id()?;
        (self.selection_session == Some(active) && self.selection.is_active())
            .then_some(&self.selection)
    }

    /// Starts a mouse drag selection inside the active session's visible viewport.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn begin_selection_drag(
        &mut self,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> CaptureRequest {
        let Some(active) = self.manager.active_session_id() else {
            return CaptureRequest::Keep;
        };
        let Some(abs_row) = self.visible_row_to_abs(active, visible_row, max_rows) else {
            return CaptureRequest::Keep;
        };
        self.selection_session = Some(active);
        self.selection.begin_drag(TermPos::new(abs_row, col))
    }

    /// Extends the active mouse drag selection inside the active session's visible viewport.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn update_selection_drag(
        &mut self,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> CaptureRequest {
        let Some(active) = self.manager.active_session_id() else {
            return CaptureRequest::Keep;
        };
        if self.selection_session != Some(active) {
            return CaptureRequest::Keep;
        }
        let Some(abs_row) = self.visible_row_to_abs(active, visible_row, max_rows) else {
            return CaptureRequest::Keep;
        };
        self.selection.update_drag(TermPos::new(abs_row, col))
    }

    /// Finishes the active mouse drag selection and releases pointer capture.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn end_selection_drag(
        &mut self,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> CaptureRequest {
        let Some(active) = self.manager.active_session_id() else {
            return self.selection.clear();
        };
        if self.selection_session != Some(active) {
            return self.selection.clear();
        }
        let abs_row = self
            .visible_row_to_abs(active, visible_row, max_rows)
            .unwrap_or(0);
        let request = self.selection.end_drag(TermPos::new(abs_row, col));
        if !self.selection.is_active() {
            self.selection_session = None;
        }
        request
    }

    /// Selects all retained scrollback and active screen content for the active session.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "wired by Wave 7B Integration Owner in popup menu host"
        )
    )]
    pub(crate) fn select_all_active(&mut self) -> bool {
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        let Some(mirror) = self.mirrors.get(&active) else {
            return false;
        };
        if self.selection.select_all(mirror) {
            self.selection_session = Some(active);
            true
        } else {
            self.selection_session = None;
            false
        }
    }

    /// Clears the active mouse selection and releases pointer capture when held.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn clear_selection(&mut self) -> CaptureRequest {
        self.selection_session = None;
        self.selection.clear()
    }

    /// Extracts the currently selected Unicode text from the active session mirror.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "wired by Wave 7B Integration Owner in clipboard copy"
        )
    )]
    pub(crate) fn selected_text(&self) -> Option<String> {
        let active = self.manager.active_session_id()?;
        if self.selection_session != Some(active) {
            return None;
        }
        let mirror = self.mirrors.get(&active)?;
        self.selection.selected_text(mirror)
    }

    /// Returns the localized right-click context menu item list for the active terminal state.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "wired by Wave 7B Integration Owner in popup menu host"
        )
    )]
    pub(crate) fn context_menu_items(&self) -> Vec<TerminalContextMenuItem> {
        build_context_menu_items(TerminalMenuState {
            has_selection: self.active_selection().is_some(),
            has_live_session: self.is_open(),
        })
    }

    /// Returns the client-side screen mirror for the currently active session, if any.
    pub(crate) fn active_mirror(&self) -> Option<&TermScreenMirror> {
        let active = self.manager.active_session_id()?;
        self.mirrors.get(&active)
    }

    /// Scrolls the active session's independent history mirror without leaking across tabs.
    pub(crate) fn scroll_active(&mut self, delta: i64, visible: usize) -> bool {
        let snapped = self.flush_pending_snap();
        let Some(active) = self.manager.active_session_id() else {
            return snapped;
        };
        let scrolled = self
            .mirrors
            .get_mut(&active)
            .is_some_and(|mirror| mirror.scroll_by(delta, visible));
        snapped || scrolled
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
        let pending_snap = active_id
            .is_some_and(|id| self.snap_pending_session.load(Ordering::Acquire) == id.raw());
        let (first_abs_row, lines, style_runs, cursor) =
            self.active_mirror()
                .map_or((0, Vec::new(), Vec::new(), None), |mirror| {
                    let offset = if pending_snap {
                        0
                    } else {
                        mirror.scroll_offset()
                    };
                    let win = mirror.visible_window(offset, max_rows);
                    (
                        win.first_abs_row,
                        win.lines.to_vec(),
                        win.style_runs.to_vec(),
                        win.cursor,
                    )
                });
        TerminalScreenView {
            status_label: self.status_label(),
            sessions,
            lines,
            style_runs,
            first_abs_row,
            cursor,
            is_starting,
            is_exited,
            has_live_session,
            failure_reason,
        }
    }

    /// Returns a concise, localized Chinese lifecycle label for UI chrome.
    pub(crate) fn status_label(&self) -> String {
        format_terminal_status(&self.manager.summaries())
    }

    /// Flushes any deferred `&self` keystroke snap request onto the target mirror.
    pub(super) fn flush_pending_snap(&mut self) -> bool {
        let raw = self.snap_pending_session.swap(0, Ordering::AcqRel);
        if raw == 0 {
            return false;
        }
        let target = TerminalSessionId::new(raw);
        self.mirrors
            .get_mut(&target)
            .is_some_and(TermScreenMirror::snap_to_bottom)
    }

    /// Converts a visible viewport row index into an absolute row index on `session_id`.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "used by selection drag hooks wired by Wave 7B Integration Owner"
        )
    )]
    fn visible_row_to_abs(
        &self,
        session_id: TerminalSessionId,
        visible_row: usize,
        max_rows: usize,
    ) -> Option<usize> {
        let mirror = self.mirrors.get(&session_id)?;
        let pending_snap = self.snap_pending_session.load(Ordering::Acquire) == session_id.raw();
        let offset = if pending_snap {
            0
        } else {
            mirror.scroll_offset()
        };
        let win = mirror.visible_window(offset, max_rows);
        let total = mirror.total_lines();
        if total == 0 {
            return None;
        }
        Some(win.first_abs_row.saturating_add(visible_row).min(total - 1))
    }
}
