// @author kongweiguang
#![deny(unsafe_code)]

//! Per-view authoritative byte-offset cursor, viewport scroll, and editor text mutations.

mod state;
mod wrap_nav;

use kode_buffer::{ByteOffset, TextBuffer};
use kode_core::services::{DocumentId, ViewId};

pub(crate) use self::state::ViewCursorState;
use self::state::{LineEdge, SelectionMode};
pub(crate) use self::wrap_nav::smart_home_rel_byte;
#[cfg(test)]
pub(crate) use self::wrap_nav::visual_row_count_for_text;
use self::wrap_nav::{scroll_into_view, shift_offset_for_edit};
use super::super::grapheme::{
    grapheme_column_on_range, next_editing_boundary, offset_at_grapheme_col, prev_editing_boundary,
};
use super::super::util::{cursor_coordinates, floor_utf8_boundary};
use super::KodeWorkbench;

impl KodeWorkbench {
    /// Returns the active view's persisted cursor and scroll snapshot.
    pub(crate) fn active_view_state(&self) -> ViewCursorState {
        let Some(view_id) = self.registry.active_view() else {
            return ViewCursorState::default();
        };
        let mut state = self.view_states.get(&view_id).copied().unwrap_or_default();
        if let Some(tab) = self.active_tab() {
            state.offset = floor_utf8_boundary(tab.buffer(), state.offset.min(tab.buffer().len()))
                .unwrap_or(0);
            let max_scroll = self.active_display_row_count().saturating_sub(1);
            state.scroll_line = state.scroll_line.min(max_scroll);
            if !state.scroll_sub_line_px.is_finite() || state.scroll_sub_line_px < 0.0 {
                state.scroll_sub_line_px = 0.0;
            }
        } else {
            state = ViewCursorState::default();
        }
        state
    }

    /// Persists and clamps cursor/scroll state for the active view.
    pub(super) fn sync_cursor_from_active_view(&mut self) {
        let Some(view_id) = self.registry.active_view() else {
            self.cursor_line = 1;
            self.cursor_column = 1;
            return;
        };
        let state = self.active_view_state();
        self.view_states.insert(view_id, state);
        if let Some(tab) = self.active_tab()
            && let Some((line, column)) = cursor_coordinates(tab.buffer(), state.offset)
        {
            self.cursor_line = line;
            self.cursor_column = column;
        } else {
            self.cursor_line = 1;
            self.cursor_column = 1;
        }
    }

    /// Updates the measured editor viewport dimensions used for caret following.
    pub(crate) fn set_viewport_metrics(&mut self, visible_lines: u64, visible_cols: usize) {
        self.visible_lines = visible_lines.max(1);
        self.visible_cols = visible_cols.max(12);
    }

    /// Returns the active view identity, if any tab is open.
    pub(crate) fn active_view_id(&self) -> Option<ViewId> {
        self.registry.active_view()
    }

    /// Selects `[start, end]` bytes in the active view and scrolls the caret into view.
    pub(crate) fn select_byte_range(&mut self, start: u64, end: u64) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let mut state = self.active_view_state();
        state.selection_anchor = Some(start);
        state.offset = end;
        state.preferred_col = None;
        self.view_states.insert(view_id, state);
        self.set_active_cursor_offset(end);
    }

    /// Vertically centers the active caret line unconditionally inside the editor viewport.
    pub(crate) fn center_active_cursor_in_viewport(&mut self) {
        let Some(view_id) = self.registry.active_view() else { return; };
        let visible = self.visible_lines.max(1);
        let target_display = self.display_row_for_line(self.cursor_line.saturating_sub(1));
        let max_scroll = self.active_display_row_count().saturating_sub(visible);
        let target_scroll = target_display.saturating_sub(visible / 2).min(max_scroll);
        if let Some(state) = self.view_states.get_mut(&view_id) {
            state.scroll_line = target_scroll;
            state.scroll_sub_line_px = 0.0;
        }
    }

    /// Jumps to 0-based `(line, col)` and aligns that declaration row with the viewport top.
    pub(crate) fn jump_to_line_col_top(&mut self, line: u64, col: u64) {
        self.jump_to_line_col(line, col);
        let Some(view_id) = self.registry.active_view() else { return; };
        let target_display = self.display_row_for_line(self.cursor_line.saturating_sub(1));
        let max_scroll = self.active_display_row_count().saturating_sub(self.visible_lines.max(1));
        if let Some(state) = self.view_states.get_mut(&view_id) {
            state.scroll_line = target_display.min(max_scroll);
            state.scroll_sub_line_px = 0.0;
        }
    }

    /// Selects `[start, end]` bytes and vertically centers the match if outside the viewport.
    pub(crate) fn select_byte_range_centered_if_offscreen(&mut self, start: u64, end: u64) {
        let Some(view_id) = self.registry.active_view() else { return; };
        let prev = self.active_view_state();
        let visible = self.visible_lines.max(1);
        self.select_byte_range(start, end);
        let target_display = self.display_row_for_line(self.cursor_line.saturating_sub(1));
        let was_visible = target_display >= prev.scroll_line
            && target_display < prev.scroll_line.saturating_add(visible);
        if !was_visible {
            self.center_active_cursor_in_viewport();
        } else if let Some(state) = self.view_states.get_mut(&view_id) {
            state.scroll_line = prev.scroll_line;
            state.scroll_sub_line_px = prev.scroll_sub_line_px;
        }
    }

    /// Returns the currently selected UTF-8 text in the active view, if non-empty.
    pub(crate) fn active_selected_text(&self) -> Option<String> {
        let (start, end) = self.active_view_state().selection_range()?;
        let tab = self.active_tab()?;
        let bytes = tab
            .buffer()
            .read_range(ByteOffset(start), ByteOffset(end))
            .ok()?;
        String::from_utf8(bytes).ok()
    }

    /// Clears the active view's selection anchor without changing cursor offset.
    pub(crate) fn clear_active_selection(&mut self) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        if let Some(state) = self.view_states.get_mut(&view_id) {
            state.clear_selection();
        }
    }

    /// Records the latest authoritative byte offset after an accepted edit transaction.
    pub(crate) fn set_active_cursor_offset(&mut self, offset: u64) {
        self.set_active_cursor_offset_inner(offset, None);
    }

    /// Records the latest cursor offset and updates horizontal scroll using grapheme columns.
    pub(super) fn set_active_cursor_offset_inner(
        &mut self,
        offset: u64,
        preferred_col: Option<usize>,
    ) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let (clamped, coords, grapheme_col, _line_count) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let clamped =
                floor_utf8_boundary(tab.buffer(), offset.min(tab.buffer().len())).unwrap_or(0);
            let coords = cursor_coordinates(tab.buffer(), clamped).unwrap_or((1, 1));
            let line_zero = coords.0.saturating_sub(1);
            let g_col = grapheme_column_on_line(tab.buffer(), line_zero, clamped);
            (clamped, coords, g_col, tab.buffer().line_count())
        };
        // Auto-expand any collapsed region hiding the caret so the caret never rests inside a fold.
        self.unfold_line(coords.0.saturating_sub(1));
        let caret_display = self.display_row_for_line(coords.0.saturating_sub(1));
        let total_display = self.active_display_row_count();
        let mut state = self.view_states.get(&view_id).copied().unwrap_or_default();
        state.offset = clamped;
        state.preferred_col = preferred_col;
        self.cursor_line = coords.0;
        self.cursor_column = coords.1;
        scroll_into_view(
            &mut state,
            caret_display,
            grapheme_col,
            total_display,
            self.visible_lines,
            self.visible_cols,
        );
        self.view_states.insert(view_id, state);
    }

    /// Transforms every inactive view cursor attached to `document_id` across an accepted edit.
    pub(super) fn transform_views_for_edit(
        &mut self,
        document_id: DocumentId,
        edit_start: u64,
        edit_end: u64,
        replacement_len: u64,
    ) {
        let active_view = self.registry.active_view();
        let views = self.registry.views_for_document(document_id);
        let new_len = self
            .registry
            .document(document_id)
            .map_or(0, |doc| doc.buffer().len());
        let edit_new_end = edit_start.saturating_add(replacement_len);
        let old_span = edit_end.saturating_sub(edit_start);
        for view_id in views {
            if Some(view_id) == active_view {
                continue;
            }
            if let Some(state) = self.view_states.get_mut(&view_id) {
                state.offset = shift_offset_for_edit(
                    state.offset,
                    edit_start,
                    edit_end,
                    replacement_len,
                    edit_new_end,
                    old_span,
                    new_len,
                );
                state.selection_anchor = state.selection_anchor.map(|anchor| {
                    shift_offset_for_edit(
                        anchor,
                        edit_start,
                        edit_end,
                        replacement_len,
                        edit_new_end,
                        old_span,
                        new_len,
                    )
                });
                state.preferred_col = None;
            }
        }
    }

    /// Scrolls the active view vertically by `delta` lines within document bounds using the
    /// unified `scroll_line + scroll_sub_line_px` value (preserving any sub-line offset).
    #[cfg(test)]
    pub(crate) fn scroll_active_vertical(&mut self, delta: i64) -> bool {
        if delta == 0 {
            return false;
        }
        let state = self.active_view_state();
        let row_h = f64::from(self.editor_row_height_px());
        let target_px = (state.scroll_line as f64) * row_h
            + state.scroll_sub_line_px.max(0.0)
            + (delta as f64) * row_h;
        let visible = self.visible_lines.max(1);
        let (changed, _) = self.scroll_active_to_top_px(target_px, visible);
        changed
    }

    /// Moves the active cursor on grapheme/CRLF boundaries, clearing any active selection.
    pub(crate) fn move_cursor(&mut self, delta_line: i64, delta_col: i64) {
        self.move_cursor_inner(delta_line, delta_col, false);
    }

    /// Extends the active selection on grapheme/CRLF boundaries from the current anchor.
    pub(crate) fn extend_cursor_selection(&mut self, delta_line: i64, delta_col: i64) {
        self.move_cursor_inner(delta_line, delta_col, true);
    }

    /// Shared cursor movement implementation supporting both plain move and selection extension.
    fn move_cursor_inner(&mut self, delta_line: i64, delta_col: i64, extend_selection: bool) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let mut current_state = self.active_view_state();
        if extend_selection {
            current_state.set_selection_from_current();
        } else {
            current_state.clear_selection();
        }
        self.view_states.insert(view_id, current_state);
        let (next_offset, next_preferred) = if delta_line != 0 {
            // Phase 1: read the current physical line and preferred column (buffer borrow released).
            let (cur_line, preferred) = {
                let Some(tab) = self.active_tab() else {
                    return;
                };
                let buffer = tab.buffer();
                let current = current_state.offset;
                let cur_line = buffer
                    .offset_to_line_col(ByteOffset(current))
                    .map_or(0, |pos| pos.line);
                let preferred = current_state
                    .preferred_col
                    .unwrap_or_else(|| grapheme_column_on_line(buffer, cur_line, current));
                (cur_line, preferred)
            };
            // Phase 2: step in display rows so a collapsed block is skipped as one row.
            let target_line = {
                let cur_display = self.display_row_for_line(cur_line);
                let total_display = self.active_display_row_count();
                let target_display = if delta_line < 0 {
                    cur_display.saturating_sub(delta_line.unsigned_abs())
                } else {
                    cur_display
                        .saturating_add(delta_line as u64)
                        .min(total_display.saturating_sub(1))
                };
                self.physical_line_for_display(target_display)
            };
            // Phase 3: resolve the byte offset on the target physical line.
            let (target, _) = {
                let Some(tab) = self.active_tab() else {
                    return;
                };
                let buffer = tab.buffer();
                let start = buffer
                    .line_to_offset(target_line)
                    .unwrap_or(ByteOffset::ZERO);
                let line_end = line_end_offset(buffer, target_line, start.0);
                offset_at_grapheme_col(buffer, start.0, line_end, preferred)
            };
            (target, Some(preferred))
        } else {
            let (current, buffer) = match self.active_tab() {
                Some(tab) => (current_state.offset, tab.buffer()),
                None => return,
            };
            if delta_col < 0 {
                let mut offset = current;
                for _ in 0..delta_col.unsigned_abs() {
                    if offset == 0 {
                        break;
                    }
                    offset = prev_editing_boundary(buffer, offset);
                }
                (offset, None)
            } else {
                let mut offset = current;
                let doc_len = buffer.len();
                for _ in 0..delta_col as u64 {
                    if offset >= doc_len {
                        break;
                    }
                    offset = next_editing_boundary(buffer, offset, doc_len);
                }
                (offset, None)
            }
        };
        self.set_active_cursor_offset_inner(next_offset, next_preferred);
    }

    /// Moves the cursor to the start (`Home`) or exact end (`End`) of the active line.
    pub(crate) fn set_cursor_column_edge(&mut self, to_end: bool) {
        let edge = if to_end {
            LineEdge::End
        } else {
            LineEdge::Start
        };
        self.set_cursor_column_edge_inner(edge, SelectionMode::Clear);
    }

    /// Extends the active selection to the start (`Shift+Home`) or end (`Shift+End`) of its line.
    #[cfg(test)]
    pub(crate) fn extend_cursor_column_edge(&mut self, to_end: bool) {
        let edge = if to_end {
            LineEdge::End
        } else {
            LineEdge::Start
        };
        self.set_cursor_column_edge_inner(edge, SelectionMode::Extend);
    }

    /// Shared line-edge navigation preserving selection anchor when `selection == Extend`.
    ///
    /// Uses Smart Home on `LineEdge::Start` (toggling between first non-whitespace and column 0).
    pub(in crate::workbench_app::controller::cursor) fn set_cursor_column_edge_inner(
        &mut self,
        edge: LineEdge,
        selection: SelectionMode,
    ) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let mut state = self.active_view_state();
        match selection {
            SelectionMode::Extend => state.set_selection_from_current(),
            SelectionMode::Clear => state.clear_selection(),
        }
        self.view_states.insert(view_id, state);
        let next_offset = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let buffer = tab.buffer();
            let current = state.offset;
            let cur_line = buffer
                .offset_to_line_col(ByteOffset(current))
                .map_or(0, |pos| pos.line);
            let start = buffer.line_to_offset(cur_line).unwrap_or(ByteOffset::ZERO);
            let end = line_end_offset(buffer, cur_line, start.0);
            match edge {
                LineEdge::Start => {
                    let read_end = end.min(start.0.saturating_add(4096));
                    let line_prefix = buffer
                        .read_range(start, ByteOffset(read_end))
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                        .unwrap_or_default();
                    let rel = usize::try_from(current.saturating_sub(start.0))
                        .unwrap_or(0)
                        .min(line_prefix.len());
                    start.0.saturating_add(smart_home_rel_byte(&line_prefix, rel) as u64)
                }
                LineEdge::End => end,
            }
        };
        self.set_active_cursor_offset_inner(next_offset, None);
    }

    /// Inserts committed text at the authoritative document byte offset, replacing selection.
    pub(crate) fn insert_text_at_cursor(&mut self, text: &str) -> Result<(), String> {
        self.replace_selection_or_insert(text)
    }

    /// Deletes the active selection, an empty bracket/quote pair, or the single CRLF/grapheme cluster before the caret.
    pub(crate) fn backspace_at_cursor(&mut self) -> Result<bool, String> {
        let (start, end) = {
            let Some(tab) = self.active_tab() else {
                return Ok(false);
            };
            let state = self.active_view_state();
            if let Some((sel_start, sel_end)) = state.selection_range() {
                (ByteOffset(sel_start), ByteOffset(sel_end))
            } else {
                let current = state.offset;
                if current == 0 {
                    return Ok(false);
                }
                if let Some((pair_s, pair_e)) = self.empty_pair_range_at_caret() {
                    (ByteOffset(pair_s), ByteOffset(pair_e))
                } else {
                    let prev = prev_editing_boundary(tab.buffer(), current);
                    (ByteOffset(prev), ByteOffset(current))
                }
            }
        };
        self.apply_tracked_edit(start, end, "", true)?;
        self.clear_active_selection();
        Ok(true)
    }

    /// Inserts tab indentation spaces at the active cursor.
    #[cfg(test)]
    pub(crate) fn insert_tab_at_cursor(&mut self, tab_spaces: u8) -> Result<(), String> {
        let spaces = " ".repeat(usize::from(tab_spaces.max(1)));
        self.insert_text_at_cursor(&spaces)
    }

    /// Drops retained view cursor/scroll state when a view is closed.
    pub(super) fn remove_view_state(&mut self, view_id: ViewId) {
        self.view_states.remove(&view_id);
    }

    /// Initializes fresh cursor state for a newly created document view.
    pub(super) fn reset_active_view_state(&mut self) {
        if let Some(view_id) = self.registry.active_view() {
            self.view_states.insert(view_id, ViewCursorState::default());
        }
        self.cursor_line = 1;
        self.cursor_column = 1;
    }
}

/// Computes the exact end-of-line byte offset before `\r`/`\n` in O(1) without scan caps.
pub(super) fn line_end_offset(buffer: &TextBuffer, line: u64, line_start: u64) -> u64 {
    let raw_end = buffer
        .line_to_offset(line.saturating_add(1))
        .map_or(buffer.len(), |offset| offset.0);
    if raw_end <= line_start {
        return line_start;
    }
    let tail_start = raw_end.saturating_sub(2).max(line_start);
    let trimmed = buffer
        .read_range(ByteOffset(tail_start), ByteOffset(raw_end))
        .map(|tail| {
            tail.iter()
                .rev()
                .take_while(|b| **b == b'\n' || **b == b'\r')
                .count() as u64
        })
        .unwrap_or(0);
    raw_end.saturating_sub(trimmed)
}

/// Computes the exact 0-based grapheme column on `line` using bounded chunked scans.
fn grapheme_column_on_line(buffer: &TextBuffer, line: u64, offset: u64) -> usize {
    let start = buffer.line_to_offset(line).unwrap_or(ByteOffset::ZERO).0;
    grapheme_column_on_range(buffer, start, offset)
}
