// @author kongweiguang
#![deny(unsafe_code)]

//! Selection, scrollback snap/clear, context-menu, and view projection methods for `TerminalSlot`.

use std::sync::atomic::Ordering;

use kode_terminal::{TerminalSessionId, TerminalSessionLifecycle};
use kpui::prelude::CaptureRequest;

use super::TerminalSlot;
use super::mirror::{TermScreenMirror, TerminalScreenView, TerminalTabView};
use super::selection::{TermPos, TerminalSelection};
use super::shell_selector::format_terminal_status;
#[cfg(test)]
use super::shell_selector::{
    TerminalContextMenuItem, TerminalMenuState, build_context_menu_items,
};

impl TerminalSlot {
    /// Snaps the active session mirror back to bottom output immediately.
    pub(crate) fn snap_active_to_bottom(&mut self) -> bool {
        self.snap_pending_session.store(0, Ordering::Release);
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        let changed = self
            .mirrors
            .get_mut(&active)
            .is_some_and(TermScreenMirror::snap_to_bottom);
        if changed {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
        changed
    }

    /// Scrolls the active session up by one viewport page height, clamped to max scrollback.
    pub(crate) fn scroll_active_page_up(&mut self) -> bool {
        let visible = self.active_mirror().map_or(1, |m| m.screen_rows().max(1));
        self.scroll_active(-(visible as i64), visible)
    }

    /// Scrolls the active session down by one viewport page height, clamped to bottom `0`.
    pub(crate) fn scroll_active_page_down(&mut self) -> bool {
        let visible = self.active_mirror().map_or(1, |m| m.screen_rows().max(1));
        self.scroll_active(visible as i64, visible)
    }

    /// Jumps the active session mirror to the oldest retained scrollback line.
    pub(crate) fn scroll_active_to_top(&mut self) -> bool {
        let snapped = self.flush_pending_snap();
        let Some(active) = self.manager.active_session_id() else {
            return snapped;
        };
        let scrolled = self.mirrors.get_mut(&active).is_some_and(|mirror| {
            let visible = mirror.screen_rows().max(1);
            mirror.scroll_to_top(visible)
        });
        if snapped || scrolled {
            self.delta_gen = self.delta_gen.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Clears retained scrollback and any active mouse selection on the active session.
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
        if mirror_cleared || sel_cleared {
            self.delta_gen = self.delta_gen.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Clears scrollback, visible buffer rows, command marks, and selection on the active session.
    pub(crate) fn clear_active_buffer(&mut self) -> bool {
        self.snap_pending_session.store(0, Ordering::Release);
        let sel_cleared = self.selection.is_active();
        let _ = self.selection.clear();
        self.selection_session = None;
        self.extras.command_blocks = kode_terminal::CommandBlockTracker::new(512);
        self.extras.last_grid_scrollback = 0;
        let cleared = self.manager.active_session_id().and_then(|id| self.mirrors.get_mut(&id)).is_some_and(TermScreenMirror::clear_buffer);
        let _ = self.write_active_bytes(b"\x0c");
        if self.extras.find.open { self.rescan_find_preserving_cursor(); }
        if cleared || sel_cleared { self.delta_gen = self.delta_gen.saturating_add(1); }
        cleared || sel_cleared
    }

    /// Returns the active selection only when it belongs to the currently selected session.
    pub(crate) fn active_selection(&self) -> Option<&TerminalSelection> {
        let active = self.manager.active_session_id()?;
        (self.selection_session == Some(active) && self.selection.is_active())
            .then_some(&self.selection)
    }

    /// Starts mouse drag selection (or double-click word select) inside the hit pane.
    ///
    /// Honors `pending_hit_pane()` set by `resolve_terminal_hit` so dragging or double-clicking
    /// inside any split terminal leaf selects text strictly within that leaf's mirror.
    pub(crate) fn begin_selection_drag(
        &mut self,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> CaptureRequest {
        let Some(target) = self
            .pending_hit_pane()
            .or_else(|| self.manager.active_session_id())
        else {
            return CaptureRequest::Keep;
        };
        let Some(abs_row) = self.visible_row_to_abs(target, visible_row, max_rows) else {
            return CaptureRequest::Keep;
        };
        let now = std::time::Instant::now();
        let count = super::selection::next_click_count(self.last_click, target, abs_row, col, now);
        if count == 2 {
            self.last_click = Some((target, abs_row, col, count, now));
            let _ = self.select_word_at(target, visible_row, col, max_rows);
            return CaptureRequest::Keep;
        }
        if count == 3 {
            self.last_click = None;
            let _ = self.select_line_at(target, visible_row, max_rows);
            return CaptureRequest::Keep;
        }
        self.last_click = Some((target, abs_row, col, 1, now));
        self.begin_selection_drag_for(target, visible_row, col, max_rows)
    }

    /// Extends the active mouse drag selection inside whichever pane owns `selection_session`.
    pub(crate) fn update_selection_drag(
        &mut self,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> CaptureRequest {
        let Some(target) = self.selection_session else {
            return CaptureRequest::Keep;
        };
        let Some(abs_row) = self.visible_row_to_abs(target, visible_row, max_rows) else {
            return CaptureRequest::Keep;
        };
        self.selection.update_drag(TermPos::new(abs_row, col))
    }

    /// Finishes the active mouse drag selection and releases pointer capture.
    pub(crate) fn end_selection_drag(
        &mut self,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> CaptureRequest {
        let Some(target) = self.selection_session else {
            return self.selection.clear();
        };
        let abs_row = self
            .visible_row_to_abs(target, visible_row, max_rows)
            .unwrap_or(0);
        let request = self.selection.end_drag(TermPos::new(abs_row, col));
        if !self.selection.is_active() {
            self.selection_session = None;
        }
        request
    }

    /// Selects all retained scrollback and active screen content for the active session.
    #[cfg(test)]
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
    pub(crate) fn clear_selection(&mut self) -> CaptureRequest {
        let had = self.selection_session.is_some() || self.selection.is_active();
        self.selection_session = None;
        self.last_click = None;
        let req = self.selection.clear();
        if had {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
        req
    }

    /// Extracts the currently selected Unicode text from the pane owning `selection_session`.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let target = self.selection_session?;
        let mirror = self.mirrors.get(&target)?;
        self.selection.selected_text(mirror)
    }

    /// Returns the localized right-click context menu item list for the active terminal state.
    #[cfg(test)]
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
        if snapped || scrolled {
            self.delta_gen = self.delta_gen.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Builds a bounded screen projection ready for `emit/bottom/terminal.rs`.
    pub(crate) fn screen_view(&self, max_rows: usize) -> TerminalScreenView {
        let summaries = self.manager.summaries();
        let active_id = self.manager.active_session_id();
        let sessions = self.project_session_tabs();
        let (is_starting, is_exited, has_live_session, failure_reason) =
            Self::summarize_active_lifecycle(&summaries, active_id);
        let pending_snap = active_id
            .is_some_and(|id| self.snap_pending_session.load(Ordering::Acquire) == id.raw());
        let (first_abs_row, scroll_offset, lines, style_runs, cursor) =
            self.active_mirror()
                .map_or((0, 0, Vec::new(), Vec::new(), None), |mirror| {
                    let offset = if pending_snap {
                        0
                    } else {
                        mirror.scroll_offset()
                    };
                    let win = mirror.visible_window(offset, max_rows);
                    (
                        win.first_abs_row,
                        offset,
                        win.lines.to_vec(),
                        win.style_runs.to_vec(),
                        win.cursor,
                    )
                });
        let command_blocks = self.visible_command_blocks(first_abs_row as u64, lines.len());
        let find_matches = self.extras.find.visible_matches(first_abs_row as u64, lines.len());
        let (split_axis, split_panes) = self.visible_split_panes(active_id, &sessions, max_rows);
        let find_match_label = if self.extras.find.matches.is_empty() {
            "0/0".to_string()
        } else {
            format!(
                "{}/{}",
                self.extras.find.active_idx + 1,
                self.extras.find.matches.len()
            )
        };
        let (available_profiles, active_profile_idx) = self.visible_profiles_with_active();
        let split_ratio = self.split_ratio_at(0).unwrap_or(0.5);
        TerminalScreenView {
            status_label: self.status_label(),
            sessions,
            lines,
            style_runs,
            first_abs_row,
            scroll_offset,
            cursor,
            is_starting,
            is_exited,
            has_live_session,
            has_selection: self.has_any_selection(),
            failure_reason,
            menu_open: self.extras.menu_open,
            menu_anchor: self.extras.menu_anchor,
            profile_menu_open: self.extras.profile_menu_open,
            available_profiles,
            active_profile_idx,
            find_open: self.extras.find.open,
            find_query: self.extras.find.query.clone(),
            find_cursor_byte: self.extras.find.cursor_byte,
            find_case_sensitive: self.extras.find.case_sensitive,
            find_regex: self.extras.find.regex_enabled,
            find_regex_error: self.extras.find.regex_error.clone(),
            find_match_label,
            find_matches,
            command_blocks,
            split_axis,
            split_ratio,
            split_panes,
            pending_close: self.pending_close.clone(),
            pending_paste: self.pending_paste(),
            hovered_link: self.extras.hovered_link.filter(|h| Some(h.session_id) == active_id),
        }
    }

    /// Projects open session summaries merged with any active inline rename draft.
    fn project_session_tabs(&self) -> Vec<TerminalTabView> {
        self.sessions_summary()
            .into_iter()
            .map(|(id, label, active)| {
                let rename = self.rename.as_ref().filter(|r| r.session_id == id);
                TerminalTabView {
                    id,
                    label,
                    active,
                    renaming: rename.is_some(),
                    rename_draft: rename.map_or_else(String::new, |r| r.draft.clone()),
                    rename_cursor_byte: rename.map_or(0, |r| r.cursor_byte),
                    rename_select_all: rename.is_some_and(|r| r.select_all),
                }
            })
            .collect()
    }

    /// Returns whether any pane (active or inactive split leaf) holds an active text selection.
    pub(crate) fn has_any_selection(&self) -> bool {
        self.selection_session.is_some() && self.selection.is_active()
    }

    /// Toggles or sets the terminal right-click context menu overlay visibility.
    pub(crate) fn set_menu_open(&mut self, open: bool) {
        self.extras.menu_open = open;
        if !open { self.extras.menu_anchor = None; }
    }

    /// Records the viewport logical origin where the terminal context menu was invoked.
    pub(crate) fn set_menu_anchor(&mut self, anchor: Option<(f32, f32)>) {
        self.extras.menu_anchor = anchor;
    }

    /// Returns the viewport logical origin for the open terminal context menu, if any.
    pub(crate) const fn menu_anchor(&self) -> Option<(f32, f32)> {
        self.extras.menu_anchor
    }

    /// Returns whether the terminal context menu overlay is currently open.
    pub(crate) const fn is_menu_open(&self) -> bool {
        self.extras.menu_open
    }

    /// Records a debounced terminal resize that commits after `RESIZE_SETTLE_MS`.
    #[cfg(test)]
    pub(crate) fn record_resize_debounced(&mut self, now: std::time::Instant, cols: u16, rows: u16) {
        self.extras.resize_debouncer.record_resize(now, cols, rows);
    }

    /// Applies any settled debounced resize and returns whether `resize_active` ran.
    pub(crate) fn poll_debounced_resize(&mut self, now: std::time::Instant) -> bool {
        if let Some((cols, rows)) = self.extras.resize_debouncer.poll_due(now) {
            self.resize_active(cols, rows);
            true
        } else {
            false
        }
    }

    /// Opens the compact `Ctrl+F` terminal find overlay and kicks off a generation-fenced scan.
    pub(crate) fn open_find_with_query(&mut self, query: String) {
        let _ = self.extras.find.begin_search(query);
        self.rescan_find_preserving_cursor();
    }

    /// Projects OSC-133 command blocks intersecting the visible viewport row range.
    pub(super) fn visible_command_blocks(
        &self,
        first_abs_row: u64,
        row_count: usize,
    ) -> Vec<super::layout_state::CommandBlockRowView> {
        let end_row = first_abs_row.saturating_add(row_count as u64);
        self.extras
            .command_blocks
            .blocks()
            .iter()
            .filter(|b| b.prompt_abs_row >= first_abs_row && b.prompt_abs_row < end_row)
            .map(|b| super::layout_state::CommandBlockRowView {
                block_id: b.id,
                abs_row: b.prompt_abs_row,
                exit_code: b.exit_code,
                foldable: b.is_foldable(),
                folded: b.folded,
                hidden_lines: b.hidden_lines(),
                duration_badge: b.duration_badge(),
            })
            .collect()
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

    /// Returns discovered shell labels and the active/default index while the picker is open.
    fn visible_profiles_with_active(&self) -> (Vec<String>, Option<usize>) {
        if !self.extras.profile_menu_open {
            return (Vec::new(), None);
        }
        let shells = self.available_shells();
        let active_idx = self
            .active_shell_command
            .as_deref()
            .and_then(|cmd| {
                shells
                    .iter()
                    .position(|p| super::shell_selector::command_matches_profile(cmd, &p.command))
            })
            .or_else(|| (!shells.is_empty()).then_some(0));
        let labels = shells.into_iter().map(|p| p.label).collect();
        (labels, active_idx)
    }

    /// Summarizes the active session lifecycle tuple `(starting, exited, live, failure_reason)`.
    fn summarize_active_lifecycle(
        summaries: &[kode_terminal::TerminalSessionSummary],
        active_id: Option<TerminalSessionId>,
    ) -> (bool, bool, bool, Option<String>) {
        let active_summary = active_id
            .and_then(|id| summaries.iter().find(|summary| summary.id() == id))
            .or_else(|| summaries.first());
        active_summary.map_or((false, false, false, None), |summary| match summary.state() {
            TerminalSessionLifecycle::Starting => (true, false, true, None),
            TerminalSessionLifecycle::Running | TerminalSessionLifecycle::Uncertain => {
                (false, false, true, None)
            }
            TerminalSessionLifecycle::Exited { .. } => (false, true, false, None),
            TerminalSessionLifecycle::Failed(reason) => (false, false, false, Some(reason.clone())),
            _ => (false, false, true, None),
        })
    }

    /// Converts a visible viewport row index into an absolute row index on `session_id`.
    pub(super) fn visible_row_to_abs(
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
