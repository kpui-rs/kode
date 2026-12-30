// @author kongweiguang
#![deny(unsafe_code)]

//! DD-15 `TerminalSlot` helpers for split-pane selection/links/ratios and enhanced find controls.

use std::sync::PoisonError;

use kode_terminal::TerminalSessionId;
use kpui::prelude::CaptureRequest;

use super::TerminalSlot;
use super::find::{FindScanMode, TerminalFindState};
use super::links::{
    HoveredTerminalLink, ResolvedLinkAction, link_and_range_at_byte, link_at_byte,
    resolve_link_action,
};
use super::selection::TermPos;

/// Minimum width or height (logical px) allowed for any split terminal pane when dragging.
pub(crate) const MIN_SPLIT_PANE_PX: f32 = 80.0;

impl TerminalSlot {
    /// Records the split pane currently targeted by pointer hit-testing.
    pub(crate) fn set_pending_hit_pane(&self, id: Option<TerminalSessionId>) {
        *self.hit_pane.lock().unwrap_or_else(PoisonError::into_inner) = id;
    }

    /// Returns the split pane recorded by the most recent `resolve_terminal_hit`.
    pub(crate) fn pending_hit_pane(&self) -> Option<TerminalSessionId> {
        *self.hit_pane.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts mouse drag selection inside an explicit terminal session pane.
    pub(crate) fn begin_selection_drag_for(
        &mut self,
        session_id: TerminalSessionId,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> CaptureRequest {
        let Some(abs_row) = self.visible_row_to_abs(session_id, visible_row, max_rows) else {
            return CaptureRequest::Keep;
        };
        self.selection_session = Some(session_id);
        self.selection.begin_drag(TermPos::new(abs_row, col))
    }

    /// Selects the full word token surrounding `(visible_row, col)` inside `session_id`.
    pub(crate) fn select_word_at(
        &mut self,
        session_id: TerminalSessionId,
        visible_row: usize,
        col: usize,
        max_rows: usize,
    ) -> bool {
        let Some(abs_row) = self.visible_row_to_abs(session_id, visible_row, max_rows) else {
            return false;
        };
        let Some(line) = self.mirrors.get(&session_id).and_then(|m| m.line_at(abs_row)) else {
            return false;
        };
        let Some((start_col, end_col)) = word_cell_span_at(line, col) else {
            return false;
        };
        self.selection_session = Some(session_id);
        let _ = self.selection.begin_drag(TermPos::new(abs_row, start_col));
        let _ = self.selection.end_drag(TermPos::new(abs_row, end_col));
        true
    }

    /// Resolves a clickable URL or `file:line[:col]` link inside an explicit split or active pane.
    pub(crate) fn resolve_link_at_session(
        &self,
        session_id: TerminalSessionId,
        visible_row: usize,
        byte_offset: usize,
        max_rows: usize,
    ) -> Option<ResolvedLinkAction> {
        let abs_row = self.visible_row_to_abs(session_id, visible_row, max_rows)?;
        let line = self.mirrors.get(&session_id)?.line_at(abs_row)?;
        let link = link_at_byte(line, byte_offset)?;
        let cwd = self
            .session_cwds
            .get(&session_id)
            .map(std::path::PathBuf::as_path);
        resolve_link_action(&link, cwd, self.workspace_root.as_deref())
    }

    /// Returns the valid clickable link span under `(visible_row, byte_offset)` for `Ctrl+Hover`.
    pub(crate) fn detect_hover_link_at_session(
        &self,
        session_id: TerminalSessionId,
        visible_row: usize,
        byte_offset: usize,
        max_rows: usize,
    ) -> Option<HoveredTerminalLink> {
        let abs_row = self.visible_row_to_abs(session_id, visible_row, max_rows)?;
        let line = self.mirrors.get(&session_id)?.line_at(abs_row)?;
        let (link, range) = link_and_range_at_byte(line, byte_offset)?;
        let cwd = self
            .session_cwds
            .get(&session_id)
            .map(std::path::PathBuf::as_path);
        resolve_link_action(&link, cwd, self.workspace_root.as_deref())?;
        Some(HoveredTerminalLink {
            session_id,
            abs_row,
            start_byte: range.start,
            end_byte: range.end,
        })
    }

    /// Updates the active `Ctrl+Hover` link span; returns `true` when the visual state changed.
    pub(crate) fn set_hovered_link(&mut self, next: Option<HoveredTerminalLink>) -> bool {
        if self.extras.hovered_link == next {
            return false;
        }
        self.extras.hovered_link = next;
        self.delta_gen = self.delta_gen.saturating_add(1);
        true
    }

    /// Toggles case-sensitive search inside the terminal find bar and re-scans immediately.
    pub(crate) fn toggle_find_case_sensitive(&mut self) {
        self.extras.find.toggle_case_sensitive();
        self.rescan_find_preserving_cursor();
    }

    /// Toggles regex search inside the terminal find bar and re-scans immediately.
    pub(crate) fn toggle_find_regex(&mut self) {
        self.extras.find.toggle_regex();
        self.rescan_find_preserving_cursor();
    }

    /// Deletes the scalar immediately after the find bar cursor and re-scans immediately.
    pub(crate) fn find_delete_forward(&mut self) {
        if self.extras.find.delete_at_cursor() {
            self.rescan_find_preserving_cursor();
        }
    }

    /// Moves the find bar cursor left and invalidates the bottom region when the caret moves.
    pub(crate) fn find_move_cursor_left(&mut self) {
        let before = self.extras.find.cursor_byte;
        self.extras.find.move_cursor_left();
        if self.extras.find.cursor_byte != before {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
    }

    /// Moves the find bar cursor right and invalidates the bottom region when the caret moves.
    pub(crate) fn find_move_cursor_right(&mut self) {
        let before = self.extras.find.cursor_byte;
        self.extras.find.move_cursor_right();
        if self.extras.find.cursor_byte != before {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
    }

    /// Moves the find bar cursor to start and invalidates the bottom region when the caret moves.
    pub(crate) fn find_move_cursor_home(&mut self) {
        let before = self.extras.find.cursor_byte;
        self.extras.find.move_cursor_home();
        if self.extras.find.cursor_byte != before {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
    }

    /// Moves the find bar cursor to end and invalidates the bottom region when the caret moves.
    pub(crate) fn find_move_cursor_end(&mut self) {
        let before = self.extras.find.cursor_byte;
        self.extras.find.move_cursor_end();
        if self.extras.find.cursor_byte != before {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
    }

    /// Returns the root split axis when the terminal pane is currently split.
    pub(crate) fn split_axis_active(&self) -> Option<super::layout_state::SplitAxis> {
        self.extras.split_tree.as_ref().and_then(|t| t.root_axis())
    }

    /// Returns the current split ratio for `divider_idx`, if present.
    pub(crate) fn split_ratio_at(&self, divider_idx: usize) -> Option<f32> {
        self.extras
            .split_tree
            .as_ref()
            .and_then(|t| t.ratio_at(divider_idx))
    }

    /// Updates the split ratio for `divider_idx`, clamped into `0.15..=0.85`.
    pub(crate) fn set_split_ratio(&mut self, divider_idx: usize, ratio: f32) -> bool {
        let Some(tree) = self.extras.split_tree.as_mut() else {
            return false;
        };
        if tree.set_ratio_at(divider_idx, ratio) {
            self.delta_gen = self.delta_gen.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Resets `divider_idx` back to `0.5` (triggered on divider double-click).
    pub(crate) fn reset_split_ratio(&mut self, divider_idx: usize) -> bool {
        self.set_split_ratio(divider_idx, 0.5)
    }

    /// Computes and applies a dragged divider ratio enforcing `MIN_SPLIT_PANE_PX` (`80 px`).
    pub(crate) fn drag_split_divider(
        &mut self,
        divider_idx: usize,
        pointer_px: f32,
        start_px: f32,
        total_px: f32,
    ) -> bool {
        if !total_px.is_finite() || total_px < MIN_SPLIT_PANE_PX * 2.0 {
            return false;
        }
        let clamped_px =
            (pointer_px - start_px).clamp(MIN_SPLIT_PANE_PX, total_px - MIN_SPLIT_PANE_PX);
        self.set_split_ratio(divider_idx, clamped_px / total_px)
    }

    /// Re-runs active terminal search preserving `cursor_byte` and updating regex error feedback.
    pub(super) fn rescan_find_preserving_cursor(&mut self) {
        let query = self.extras.find.query.clone();
        let cursor = self.extras.find.cursor_byte;
        let mode = FindScanMode {
            case_sensitive: self.extras.find.case_sensitive,
            regex: self.extras.find.regex_enabled,
        };
        let generation = self
            .extras
            .find
            .begin_search_keep_cursor(query.clone(), cursor);
        let rows: Vec<(u64, String)> = self
            .active_mirror()
            .map(|mirror| {
                (0..mirror.total_lines())
                    .filter_map(|i| mirror.line_at(i).map(|s| (i as u64, s.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        let borrowed: Vec<(u64, &str)> = rows.iter().map(|(r, s)| (*r, s.as_str())).collect();
        match TerminalFindState::scan_lines_with_mode(&query, mode, &borrowed) {
            Ok(matches) => {
                self.extras.find.regex_error = None;
                let _ = self.extras.find.apply_results(generation, matches);
                // Scroll the active match into view immediately so users never see a `1/N` count
                // with zero visible active highlight after typing a query or toggling `Aa`/`.*`.
                if let Some(active) = self.extras.find.active_match() {
                    self.scroll_to_find_match(active.abs_row as usize);
                }
            }
            Err(err) => {
                self.extras.find.regex_error = Some(err);
                let _ = self.extras.find.apply_results(generation, Vec::new());
            }
        }
        self.delta_gen = self.delta_gen.saturating_add(1);
    }

    /// Computes visible find matches for an individual split leaf mirror.
    pub(super) fn pane_visible_find_matches(
        &self,
        id: TerminalSessionId,
        first_abs_row: usize,
        row_count: usize,
    ) -> Vec<(super::find::TerminalFindMatch, bool)> {
        if !self.extras.find.open || self.extras.find.query.is_empty() || row_count == 0 {
            return Vec::new();
        }
        let Some(mirror) = self.mirrors.get(&id) else {
            return Vec::new();
        };
        let end_row = first_abs_row
            .saturating_add(row_count)
            .min(mirror.total_lines());
        let rows: Vec<(u64, String)> = (first_abs_row..end_row)
            .filter_map(|i| mirror.line_at(i).map(|s| (i as u64, s.to_owned())))
            .collect();
        let borrowed: Vec<(u64, &str)> = rows.iter().map(|(r, s)| (*r, s.as_str())).collect();
        let mode = FindScanMode {
            case_sensitive: self.extras.find.case_sensitive,
            regex: self.extras.find.regex_enabled,
        };
        let Ok(matches) =
            TerminalFindState::scan_lines_with_mode(&self.extras.find.query, mode, &borrowed)
        else {
            return Vec::new();
        };
        // Compare against global active match identity `(abs_row, start_byte, end_byte)` instead
        // of the window-local index so scrolling never highlights match #0 in-view by mistake.
        let active_match = if self.manager.active_session_id() == Some(id) {
            self.extras.find.active_match()
        } else {
            None
        };
        matches
            .into_iter()
            .map(|m| (m, active_match == Some(m)))
            .collect()
    }
}

/// Computes the half-open cell-column span of the word token at `target_col` inside `line`.
fn word_cell_span_at(line: &str, target_col: usize) -> Option<(usize, usize)> {
    if line.is_empty() {
        return None;
    }
    let mut cells: Vec<(usize, usize, char)> = Vec::new();
    let mut col = 0_usize;
    for ch in line.chars() {
        let mut buf = [0_u8; 4];
        let w = super::selection::cluster_cell_width(ch.encode_utf8(&mut buf));
        cells.push((col, col.saturating_add(w.max(1)), ch));
        col = col.saturating_add(w);
    }
    let hit_idx = cells
        .iter()
        .position(|&(s, e, _)| target_col >= s && target_col < e)
        .or_else(|| cells.len().checked_sub(1))?;
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let target_kind = is_word(cells[hit_idx].2);
    if !target_kind && cells[hit_idx].2.is_whitespace() {
        return None;
    }
    let mut left = hit_idx;
    while left > 0
        && is_word(cells[left - 1].2) == target_kind
        && !cells[left - 1].2.is_whitespace()
    {
        left -= 1;
    }
    let mut right = hit_idx;
    while right + 1 < cells.len()
        && is_word(cells[right + 1].2) == target_kind
        && !cells[right + 1].2.is_whitespace()
    {
        right += 1;
    }
    Some((cells[left].0, cells[right].1))
}

#[cfg(test)]
mod tests {
    use kode_terminal::driver::TerminalTransport;
    use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};

    use super::*;
    use crate::workbench_app::terminal::layout_state::SplitAxis;

    #[test]
    fn split_pane_find_highlights_exact_global_active_match_when_scrolled() {
        let mut slot = TerminalSlot::new();
        let pane_a = slot
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open A failed: {e}"));
        let pane_b = slot
            .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("split B failed: {e}"));
        assert!(slot.switch_session(pane_a));

        // Seed 6 rows containing "hit" on rows 0, 1, 3, 5 in pane A and row 0 in pane B.
        for (id, lines) in [
            (pane_a, ["hit0", "hit1", "none", "hit3", "none", "hit5"]),
            (pane_b, ["hitB", "none", "none", "none", "none", "none"]),
        ] {
            let mut delta = GridDelta::new(
                TerminalRevision::INITIAL,
                TerminalSnapshotMeta::new(TerminalRevision::new(1), 16, 6),
            )
            .with_full_repaint(true);
            for (row_idx, text) in lines.iter().enumerate() {
                let mut cells = vec![TermCell::BLANK; 16];
                for (i, ch) in text.chars().enumerate() {
                    cells[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
                }
                assert!(delta.push_dirty_row(row_idx as u16, &cells));
            }
            assert!(slot.apply_mirror_delta_for_test(id, id == pane_a, &delta));
        }

        slot.open_find_with_query("hit".to_string());
        // Global matches in pane A: 0 (row 0), 1 (row 1), 2 (row 3), 3 (row 5).
        // Select match #3 (row 5).
        let _ = slot.find_next_match();
        let _ = slot.find_next_match();
        let active = slot.find_next_match();
        assert_eq!(active.map(|m| m.abs_row), Some(5));

        // Scrolled window covering rows [2..6): matches on rows 3 and 5 are visible; only row 5
        // must be marked active (never row 3 which is window-local idx 0).
        let visible_a = slot.pane_visible_find_matches(pane_a, 2, 4);
        assert_eq!(visible_a.len(), 2);
        assert_eq!((visible_a[0].0.abs_row, visible_a[0].1), (3, false));
        assert_eq!((visible_a[1].0.abs_row, visible_a[1].1), (5, true));

        // Window [0..4) does not contain global active match (row 5) -> none active.
        let scrolled_away = slot.pane_visible_find_matches(pane_a, 0, 4);
        assert!(scrolled_away.iter().all(|&(_, is_active)| !is_active));

        // Inactive split pane B never highlights active match.
        let visible_b = slot.pane_visible_find_matches(pane_b, 0, 6);
        assert!(visible_b.iter().all(|&(_, is_active)| !is_active));
    }

    #[test]
    fn find_auto_scrolls_scrolled_match_into_viewport_and_bumps_delta_gen() {
        let mut slot = TerminalSlot::new();
        let pane_a = slot
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open A failed: {e}"));
        let _pane_b = slot
            .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("split B failed: {e}"));
        assert!(slot.switch_session(pane_a));

        // Build 30 lines (screen_rows = 7, scrollback = 23) with "MATCH_" on rows 0..30
        // matching the real split-find scenario where bottom viewport initially shows 23..30.
        let mut prev = TerminalRevision::INITIAL;
        for step in 0..=23_u32 {
            let next = TerminalRevision::new(prev.raw() + 1);
            let mut delta = GridDelta::new(
                prev,
                TerminalSnapshotMeta::new(next, 24, 7).with_scrollback_lines(step),
            )
            .with_full_repaint(true);
            for r in 0..7_u16 {
                let mut cells = vec![TermCell::BLANK; 24];
                let line = format!("MATCH_{:02}", step as usize + usize::from(r));
                for (i, ch) in line.chars().enumerate() {
                    cells[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
                }
                assert!(delta.push_dirty_row(r, &cells));
            }
            assert!(slot.apply_mirror_delta_for_test(pane_a, true, &delta));
            prev = next;
        }

        // Start scrolled at bottom showing the last 7 lines.
        let initial_view = slot.screen_view(7);
        assert_eq!(initial_view.scroll_offset, 0);
        assert!(initial_view.first_abs_row > 0);
        let gen_before = slot.delta_gen();

        // Opening find selects match #0 (row 0, scrolled far above viewport) and MUST scroll it
        // into `[first_abs_row, first_abs_row + 7)` while bumping `delta_gen`.
        slot.open_find_with_query("MATCH_".to_string());
        assert!(slot.delta_gen() > gen_before);
        let view_open = slot.screen_view(7);
        let active_0 = slot
            .extras
            .find
            .active_match()
            .unwrap_or_else(|| panic!("expected active match 0"));
        assert_eq!((active_0.start_byte, active_0.end_byte), (0, 6));
        assert!(
            (active_0.abs_row as usize) >= view_open.first_abs_row
                && (active_0.abs_row as usize) < view_open.first_abs_row + view_open.lines.len(),
            "active match row {} must lie inside [{}..{})",
            active_0.abs_row,
            view_open.first_abs_row,
            view_open.first_abs_row + view_open.lines.len()
        );
        assert!(view_open.scroll_offset > 0);

        // Verify split-pane visible match list marks exactly the active match with exact byte range.
        let visible = slot.pane_visible_find_matches(pane_a, view_open.first_abs_row, 7);
        assert_eq!(visible.len(), 7);
        let active_entries: Vec<_> = visible.iter().filter(|&&(_, active)| active).collect();
        assert_eq!(active_entries.len(), 1);
        assert_eq!(active_entries[0].0, active_0);

        // Step backwards (wraparound to last match at bottom) and verify viewport follows it.
        let gen_prev = slot.delta_gen();
        let last = slot
            .find_prev_match()
            .unwrap_or_else(|| panic!("expected wrapped last match"));
        assert!(slot.delta_gen() > gen_prev);
        let view_last = slot.screen_view(7);
        assert!(
            (last.abs_row as usize) >= view_last.first_abs_row
                && (last.abs_row as usize) < view_last.first_abs_row + view_last.lines.len(),
            "wrapped last match row {} must lie inside [{}..{})",
            last.abs_row,
            view_last.first_abs_row,
            view_last.first_abs_row + view_last.lines.len()
        );
        assert_eq!(view_last.scroll_offset, 0);
    }
}
