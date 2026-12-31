// @author kongweiguang
#![deny(unsafe_code)]

//! Extended `TerminalSlot` helpers for split panes, find navigation, OSC-133 jumps, and links.

use kode_terminal::TerminalSessionId;
use kode_terminal::driver::TerminalTransport;

use super::TerminalSlot;
use super::find::TerminalFindMatch;
use super::layout_state::{SplitAxis, TerminalSplitTree};
#[cfg(test)]
use super::links::ResolvedLinkAction;
use super::mirror::TerminalTabView;
use super::view_types::TerminalSplitPaneView;

impl TerminalSlot {
    /// Splits the active terminal view along `axis` with a newly spawned native pane.
    pub(crate) fn split_active(&mut self, axis: SplitAxis) {
        let Some(cmd) = self
            .active_shell_command
            .clone()
            .or_else(|| self.available_shells().into_iter().next().map(|p| p.command))
        else {
            return;
        };
        let transport = super::shell_selector::native_transport_for_command(&cmd);
        let _ = self.split_active_with_transport(axis, transport);
    }

    /// Toggles the floating shell profile popover and invalidates bottom header state.
    pub(crate) fn toggle_profile_menu(&mut self) {
        self.extras.profile_menu_open = !self.extras.profile_menu_open;
        self.delta_gen = self.delta_gen.saturating_add(1);
    }

    /// Returns whether the floating shell profile popover is currently expanded.
    pub(crate) const fn is_profile_menu_open(&self) -> bool {
        self.extras.profile_menu_open
    }

    /// Dismisses the floating shell profile popover if open and invalidates header state.
    pub(crate) fn close_profile_menu(&mut self) -> bool {
        if self.extras.profile_menu_open {
            self.extras.profile_menu_open = false;
            self.delta_gen = self.delta_gen.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Spawns a new native terminal session for the discovered shell profile at `index`.
    pub(crate) fn open_shell_profile(&mut self, index: usize) -> Result<TerminalSessionId, String> {
        let was_open = self.extras.profile_menu_open;
        self.extras.profile_menu_open = false;
        let profiles = self.available_shells();
        let Some(profile) = profiles.get(index) else {
            if was_open {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return Err("invalid shell profile index".to_string());
        };
        let command = profile.command.clone();
        self.open_shell(&command)
    }

    /// Inserts typed search characters at the find input cursor and re-scans immediately.
    pub(crate) fn append_find_query(&mut self, text: &str) {
        if self.extras.find.insert_text_at_cursor(text) {
            self.rescan_find_preserving_cursor();
        }
    }

    /// Deletes the Unicode scalar before the find input cursor and re-scans immediately.
    pub(crate) fn pop_find_query(&mut self) {
        if self.extras.find.backspace_at_cursor() {
            self.rescan_find_preserving_cursor();
        }
    }

    /// Splits the active terminal view along `axis` using an explicit `TerminalTransport`.
    ///
    /// Inherits the active session's known working directory (falling back to workspace root and
    /// user home) and synchronizes `split_tree.active_leaf` with the live active session so
    /// splitting after switching panes targets the focused pane.
    pub(crate) fn split_active_with_transport(
        &mut self,
        axis: SplitAxis,
        transport: TerminalTransport,
    ) -> Result<TerminalSessionId, String> {
        let active = self
            .manager
            .active_session_id()
            .ok_or_else(|| "no active terminal session".to_string())?;
        let cwd = self.effective_spawn_cwd(Some(active));
        let workspace_gen = self.workspace_gen;
        let new_id = self.open_in(transport, cwd.as_deref(), workspace_gen)?;
        let tree = self
            .extras
            .split_tree
            .get_or_insert_with(|| TerminalSplitTree::single(active));
        if tree.leaves().contains(&active) {
            tree.active_leaf = active;
        }
        let _ = tree.split_active(axis, new_id);
        tree.clamp_ratios();
        Ok(new_id)
    }

    /// Moves focus to the previous (`forward = false`) or next (`forward = true`) split pane.
    ///
    /// Returns `false` when fewer than two split panes exist so `Alt+Left/Right` falls through.
    pub(crate) fn focus_adjacent_split_pane(&mut self, forward: bool) -> bool {
        let Some(leaves) = self.extras.split_tree.as_ref().map(TerminalSplitTree::leaves) else {
            return false;
        };
        if leaves.len() < 2 {
            return false;
        }
        let current = self
            .manager
            .active_session_id()
            .and_then(|id| leaves.iter().position(|&leaf| leaf == id))
            .unwrap_or(0);
        let next_idx = if forward {
            (current + 1) % leaves.len()
        } else {
            (current + leaves.len() - 1) % leaves.len()
        };
        let target = leaves[next_idx];
        if let Some(tree) = self.extras.split_tree.as_mut() {
            tree.active_leaf = target;
        }
        if self.switch_session(target) {
            self.delta_gen = self.delta_gen.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Returns whether the compact terminal find overlay is currently open.
    pub(crate) const fn is_find_open(&self) -> bool {
        self.extras.find.open
    }

    /// Advances active search focus to the next match with wraparound.
    pub(crate) fn find_next_match(&mut self) -> Option<TerminalFindMatch> {
        let target = self.extras.find.select_next()?;
        self.scroll_to_find_match(target.abs_row as usize);
        self.delta_gen = self.delta_gen.saturating_add(1);
        Some(target)
    }

    /// Moves active search focus to the previous match with wraparound.
    pub(crate) fn find_prev_match(&mut self) -> Option<TerminalFindMatch> {
        let target = self.extras.find.select_prev()?;
        self.scroll_to_find_match(target.abs_row as usize);
        self.delta_gen = self.delta_gen.saturating_add(1);
        Some(target)
    }

    /// Closes the terminal find overlay and clears stale highlight results and regex errors.
    pub(crate) fn close_find(&mut self) {
        let was_open = self.extras.find.open;
        self.extras.find.open = false;
        self.extras.find.regex_error = None;
        self.extras.find.matches.clear();
        self.extras.find.active_idx = 0;
        if was_open {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
    }

    /// Jumps to the previous OSC-133 command prompt strictly before the current viewport.
    pub(crate) fn jump_prev_command(&mut self) -> Option<u64> {
        let current = self.active_first_abs_row() as u64;
        let target = self.extras.command_blocks.prev_block_row(current)?;
        self.scroll_to_abs_row(target as usize);
        Some(target)
    }

    /// Jumps to the next OSC-133 command prompt strictly after the current viewport.
    pub(crate) fn jump_next_command(&mut self) -> Option<u64> {
        let current = self.active_first_abs_row() as u64;
        let target = self.extras.command_blocks.next_block_row(current)?;
        self.scroll_to_abs_row(target as usize);
        Some(target)
    }

    /// Resolves a clickable URL or `file:line[:col]` link under `(visible_row, byte_offset)`.
    #[cfg(test)]
    pub(crate) fn resolve_link_at(
        &self,
        visible_row: usize,
        byte_offset: usize,
        max_rows: usize,
    ) -> Option<ResolvedLinkAction> {
        let active = self.manager.active_session_id()?;
        self.resolve_link_at_session(active, visible_row, byte_offset, max_rows)
    }

    /// Builds multi-pane projections when `split_tree` holds at least two live sessions.
    pub(super) fn visible_split_panes(
        &self,
        active_id: Option<TerminalSessionId>,
        sessions: &[TerminalTabView],
        max_rows: usize,
    ) -> (Option<SplitAxis>, Vec<TerminalSplitPaneView>) {
        let Some(tree) = self.extras.split_tree.as_ref() else {
            return (None, Vec::new());
        };
        let leaves = tree.leaves();
        if leaves.len() < 2 {
            return (None, Vec::new());
        }
        let panes: Vec<_> = leaves
            .into_iter()
            .filter_map(|id| {
                let mirror = self.mirrors.get(&id)?;
                let win = mirror.visible_window(mirror.scroll_offset(), max_rows);
                let label = sessions
                    .iter()
                    .find(|s| s.id == id)
                    .map_or_else(|| format!("term {}", id.raw()), |s| s.label.clone());
                let selection = (self.selection_session == Some(id) && self.selection.is_active())
                    .then(|| self.selection.clone());
                let find_matches = self.pane_visible_find_matches(id, win.first_abs_row, win.lines.len());
                let command_blocks = if active_id == Some(id) {
                    self.visible_command_blocks(win.first_abs_row as u64, win.lines.len())
                } else {
                    Vec::new()
                };
                Some(TerminalSplitPaneView {
                    id,
                    label,
                    active: active_id == Some(id),
                    lines: win.lines.to_vec(),
                    style_runs: win.style_runs.to_vec(),
                    first_abs_row: win.first_abs_row,
                    cursor: win.cursor,
                    selection,
                    find_matches,
                    command_blocks,
                    hovered_link: self.extras.hovered_link.filter(|h| h.session_id == id),
                })
            })
            .collect();
        if panes.len() < 2 {
            (None, Vec::new())
        } else {
            (tree.root_axis(), panes)
        }
    }

    /// Returns the first absolute row currently visible in the active mirror.
    fn active_first_abs_row(&self) -> usize {
        self.active_mirror().map_or(0, |m| {
            m.visible_window(m.scroll_offset(), m.screen_rows().max(1))
                .first_abs_row
        })
    }

    /// Applies one `GridDelta` into `id`'s mirror and synchronizes active `OSC 133` prompt marks.
    ///
    /// Keeps prompt block row numbers locked to the bounded UI mirror even after scrollback
    /// eviction drops older lines at `MAX_SCROLLBACK_LINES`.
    #[cfg(test)]
    pub(crate) fn apply_mirror_delta_for_test(
        &mut self,
        id: TerminalSessionId,
        is_active: bool,
        delta: &kode_terminal::GridDelta,
    ) -> bool {
        self.apply_mirror_delta(id, is_active, delta).applied
    }

    pub(super) fn apply_mirror_delta(
        &mut self,
        id: TerminalSessionId,
        is_active: bool,
        delta: &kode_terminal::GridDelta,
    ) -> super::view_types::ApplyOutcome {
        let mirror = self
            .mirrors
            .entry(id)
            .or_insert_with(|| super::mirror::TermScreenMirror::new(delta.meta().cols(), delta.meta().rows()));
        let prev_prefix = mirror.total_lines().saturating_sub(mirror.screen_rows());
        let outcome = mirror.apply_delta_with_invalidation(delta);
        let next_prefix = mirror.total_lines().saturating_sub(mirror.screen_rows());
        if outcome.applied && is_active {
            let new_sb = delta.meta().scrollback_lines();
            let prev_sb = self.extras.last_grid_scrollback;
            let promoted = new_sb.saturating_sub(prev_sb) as usize;
            let drained = prev_prefix.saturating_add(promoted).saturating_sub(next_prefix);
            if drained > 0 {
                self.extras.command_blocks.shift_rows_up(drained as u64);
            } else if new_sb == 0 && prev_sb > 0 {
                self.extras.command_blocks = kode_terminal::CommandBlockTracker::new(512);
            }
            self.extras.last_grid_scrollback = new_sb;
            for rec in delta.osc_133_events() {
                let abs_row = next_prefix.saturating_add(usize::from(rec.screen_row)) as u64;
                self.extras
                    .command_blocks
                    .apply_event(rec.event, abs_row, rec.timestamp_ms);
            }
        }
        outcome
    }

    /// Scrolls the active mirror so `abs_row` is centered inside the visible viewport.
    ///
    /// Uses `min(mirror.screen_rows(), desired_size.1)` so scrolling never assumes rows clipped
    /// below a shorter dock are visible, reserves space for the docked find bar when open, clamps
    /// cleanly to `[0, max_scrollback]`, and flushes pending snap before bumping `delta_gen`.
    pub(super) fn scroll_to_find_match(&mut self, abs_row: usize) {
        let snapped = self.flush_pending_snap();
        let divisor = match self.extras.split_tree.as_ref() {
            Some(tree) if tree.root_axis() == Some(SplitAxis::Horizontal) => {
                tree.leaves().len().max(1)
            }
            _ => 1,
        };
        let Some(active) = self.manager.active_session_id() else {
            if snapped {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return;
        };
        let Some(mirror) = self.mirrors.get_mut(&active) else {
            if snapped {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return;
        };
        let total = mirror.total_lines();
        if total == 0 || abs_row >= total {
            if snapped {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return;
        }
        let dock_rows = usize::from(self.desired_size.1.max(1));
        let raw_rows = (mirror.screen_rows().min(dock_rows) / divisor).max(1);
        let find_bar_rows = if self.extras.find.open && raw_rows > 4 {
            2
        } else {
            0
        };
        let visible_rows = raw_rows.saturating_sub(find_bar_rows).max(1);
        let max_offset = total.saturating_sub(raw_rows);
        let current = mirror.scroll_offset().min(max_offset);
        let current_end = total.saturating_sub(current);
        let current_start = current_end.saturating_sub(raw_rows);
        let visible_end = current_start.saturating_add(visible_rows).min(current_end);
        let margin = if visible_rows > 5 { 2 } else { 0 };
        if abs_row >= current_start.saturating_add(margin)
            && abs_row < visible_end.saturating_sub(margin)
        {
            if snapped {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return;
        }
        let desired_start = abs_row.saturating_sub(visible_rows / 2);
        let desired_end = desired_start.saturating_add(raw_rows).min(total);
        let desired_offset = total.saturating_sub(desired_end).min(max_offset);
        let scrolled = mirror.scroll_by(current as i64 - desired_offset as i64, raw_rows);
        if snapped || scrolled {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
    }

    /// Scrolls the active mirror so `abs_row` aligns near the top of the visible viewport.
    fn scroll_to_abs_row(&mut self, abs_row: usize) {
        let snapped = self.flush_pending_snap();
        let Some(active) = self.manager.active_session_id() else {
            if snapped {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return;
        };
        let Some(mirror) = self.mirrors.get_mut(&active) else {
            if snapped {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return;
        };
        let total = mirror.total_lines();
        if total == 0 || abs_row >= total {
            if snapped {
                self.delta_gen = self.delta_gen.saturating_add(1);
            }
            return;
        }
        let rows = mirror.screen_rows().max(1);
        let max_offset = total.saturating_sub(rows);
        let desired_offset = total.saturating_sub(abs_row.saturating_add(rows)).min(max_offset) as i64;
        let current = mirror.scroll_offset() as i64;
        let scrolled = mirror.scroll_by(current - desired_offset, rows);
        if snapped || scrolled {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
    }
}
