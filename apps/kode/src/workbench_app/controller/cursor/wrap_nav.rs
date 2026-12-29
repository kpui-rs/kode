// @author kongweiguang
#![deny(unsafe_code)]

//! Word-wrap visual-row navigation, Smart Home, and visual-row scroll helpers (`WrapMode::Word`).

use kode_buffer::ByteOffset;
use kode_editor::view::word_wrap::{
    WrappedEdge, compute_word_wrap_breaks, doc_byte_to_visual, move_visual_vertical,
    wrapped_home_end,
};

use super::super::super::KodeWorkbench;
use super::super::super::util::{cursor_coordinates, floor_utf8_boundary};
use super::line_end_offset;
use super::state::{LineEdge, SelectionMode};

/// Maximum document bytes inspected as one contiguous string for visual-wrap motion.
const MAX_WRAP_MOTION_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum line bytes inspected when computing visual row counts for scrollbars/viewports.
const MAX_WRAP_COUNT_LINE_BYTES: u64 = 64 * 1024;

/// Computes the Smart Home target inside one logical line slice: toggles between the first
/// non-whitespace byte and byte 0.
#[must_use]
pub(crate) fn smart_home_rel_byte(line_text: &str, rel_byte: usize) -> usize {
    let clamped = clamp_utf8(line_text, rel_byte);
    let first_non_ws = line_text
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    if clamped != first_non_ws {
        first_non_ws
    } else {
        0
    }
}

/// Computes the total visual wrapped row count for `text` using `WrapMode::Word` breaks.
#[cfg(test)]
#[must_use]
pub(crate) fn visual_row_count_for_text(text: &str, max_columns: usize, tab_width: usize) -> u64 {
    if text.is_empty() {
        return 1;
    }
    let cols = max_columns.max(1);
    let tab = tab_width.max(1);
    let mut rows = 0_u64;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let breaks = compute_word_wrap_breaks(line, cols, tab);
        rows = rows.saturating_add(breaks.rows() as u64);
    }
    rows.max(1)
}

/// Computes the visual wrapped row offset from line 0 up to `(target_line0, rel_byte)`.
#[must_use]
pub(crate) fn visual_row_of_buffer_offset(
    buffer: &kode_buffer::TextBuffer,
    offset: u64,
    max_columns: usize,
    tab_width: usize,
) -> u64 {
    let doc_len = buffer.len();
    let clamped = floor_utf8_boundary(buffer, offset.min(doc_len)).unwrap_or(0);
    let Ok(pos) = buffer.offset_to_line_col(ByteOffset(clamped)) else {
        return 0;
    };
    let cols = max_columns.max(1);
    let tab = tab_width.max(1);
    let mut visual_row = 0_u64;
    for line_idx in 0..pos.line {
        let line = read_line_bounded(buffer, line_idx);
        visual_row = visual_row.saturating_add(compute_word_wrap_breaks(&line, cols, tab).rows() as u64);
    }
    let cur_start = buffer.line_to_offset(pos.line).unwrap_or(ByteOffset::ZERO).0;
    let cur_line = read_line_bounded(buffer, pos.line);
    let rel = usize::try_from(clamped.saturating_sub(cur_start))
        .unwrap_or(0)
        .min(cur_line.len());
    let breaks = compute_word_wrap_breaks(&cur_line, cols, tab);
    let (seg_idx, _) = doc_byte_to_visual(&cur_line, &breaks, rel);
    visual_row.saturating_add(seg_idx as u64)
}

/// Target edge and selection mode for visual-segment Home/End motion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WrappedEdgeAction {
    Home,
    End,
    ExtendHome,
    ExtendEnd,
}

impl KodeWorkbench {
    /// Moves to Smart Home (or wrapped segment start) without exposing internal edge enums.
    pub(crate) fn move_wrapped_home(&mut self, wrap_columns: Option<usize>, tab_width: usize) {
        self.set_cursor_wrapped_edge(WrappedEdgeAction::Home, wrap_columns, tab_width);
    }

    /// Moves to wrapped segment end (or physical line end).
    pub(crate) fn move_wrapped_end(&mut self, wrap_columns: Option<usize>, tab_width: usize) {
        self.set_cursor_wrapped_edge(WrappedEdgeAction::End, wrap_columns, tab_width);
    }

    /// Extends selection to Smart Home (or wrapped segment start).
    pub(crate) fn extend_wrapped_home(&mut self, wrap_columns: Option<usize>, tab_width: usize) {
        self.set_cursor_wrapped_edge(WrappedEdgeAction::ExtendHome, wrap_columns, tab_width);
    }

    /// Extends selection to wrapped segment end (or physical line end).
    pub(crate) fn extend_wrapped_end(&mut self, wrap_columns: Option<usize>, tab_width: usize) {
        self.set_cursor_wrapped_edge(WrappedEdgeAction::ExtendEnd, wrap_columns, tab_width);
    }

    /// Total visual wrapped rows across the active document when word wrap is enabled.
    #[must_use]
    pub(crate) fn active_visual_row_count(
        &self,
        wrap_columns: Option<usize>,
        tab_width: usize,
    ) -> u64 {
        let Some(cols) = wrap_columns else {
            return self.active_display_row_count();
        };
        let Some(tab) = self.active_tab() else {
            return 1;
        };
        let buffer = tab.buffer();
        let line_count = buffer.line_count();
        if line_count == 0 {
            return 1;
        }
        let max_cols = cols.max(1);
        let tab_w = tab_width.max(1);
        let mut total = 0_u64;
        for line_idx in 0..line_count {
            let line = read_line_bounded(buffer, line_idx);
            let breaks = compute_word_wrap_breaks(&line, max_cols, tab_w);
            total = total.saturating_add(breaks.rows() as u64);
        }
        total.max(1)
    }

    /// Moves or extends the active cursor vertically by visual wrapped rows, preserving `goal_col`.
    ///
    /// Locks `scroll_col = 0` when `wrap_columns` is `Some`.
    pub(crate) fn move_cursor_visual_vertical(
        &mut self,
        delta_rows: i64,
        extend_selection: bool,
        wrap_columns: usize,
        tab_width: usize,
    ) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let mut state = self.active_view_state();
        if extend_selection {
            state.set_selection_from_current();
        } else {
            state.clear_selection();
        }
        let (next_offset, next_goal) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let buffer = tab.buffer();
            if buffer.len() > MAX_WRAP_MOTION_BYTES {
                return;
            }
            let Ok(text) = buffer.read_text() else {
                return;
            };
            let clamped = floor_utf8_boundary(buffer, state.offset.min(buffer.len())).unwrap_or(0) as usize;
            let (moved, goal) = move_visual_vertical(
                &text,
                clamped,
                delta_rows as isize,
                state.preferred_col,
                wrap_columns.max(1),
                tab_width.max(1),
            );
            (moved as u64, Some(goal))
        };
        state.scroll_col = 0;
        self.view_states.insert(view_id, state);
        self.set_active_cursor_offset_for_wrap(next_offset, next_goal, Some(wrap_columns), tab_width);
    }

    /// Moves or extends to the visual wrapped segment edge (`SmartHome` / `HardHome` / `End`).
    fn set_cursor_wrapped_edge(
        &mut self,
        action: WrappedEdgeAction,
        wrap_columns: Option<usize>,
        tab_width: usize,
    ) {
        let (to_end, extend_selection) = match action {
            WrappedEdgeAction::Home => (false, false),
            WrappedEdgeAction::End => (true, false),
            WrappedEdgeAction::ExtendHome => (false, true),
            WrappedEdgeAction::ExtendEnd => (true, true),
        };
        let edge = if to_end {
            LineEdge::End
        } else {
            LineEdge::Start
        };
        let mode = if extend_selection {
            SelectionMode::Extend
        } else {
            SelectionMode::Clear
        };
        let Some(cols) = wrap_columns else {
            self.set_cursor_column_edge_inner(edge, mode);
            return;
        };
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let mut state = self.active_view_state();
        match mode {
            SelectionMode::Extend => state.set_selection_from_current(),
            SelectionMode::Clear => state.clear_selection(),
        }
        state.scroll_col = 0;
        self.view_states.insert(view_id, state);
        let next_offset = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let buffer = tab.buffer();
            let current = floor_utf8_boundary(buffer, state.offset.min(buffer.len())).unwrap_or(0);
            let cur_line = buffer
                .offset_to_line_col(ByteOffset(current))
                .map_or(0, |pos| pos.line);
            let line_start = buffer.line_to_offset(cur_line).unwrap_or(ByteOffset::ZERO).0;
            let line_text = read_line_bounded(buffer, cur_line);
            let rel = usize::try_from(current.saturating_sub(line_start))
                .unwrap_or(0)
                .min(line_text.len());
            let breaks = compute_word_wrap_breaks(&line_text, cols.max(1), tab_width.max(1));
            let target_edge = if to_end {
                WrappedEdge::End
            } else {
                WrappedEdge::SmartHome
            };
            let next_rel = wrapped_home_end(&line_text, &breaks, rel, target_edge);
            line_start.saturating_add(next_rel as u64)
        };
        self.set_active_cursor_offset_for_wrap(next_offset, None, Some(cols), tab_width);
    }

    /// Updates cursor offset and scrolls viewport using visual wrapped rows when `wrap_columns` is `Some`.
    pub(crate) fn set_active_cursor_offset_for_wrap(
        &mut self,
        offset: u64,
        preferred_col: Option<usize>,
        wrap_columns: Option<usize>,
        tab_width: usize,
    ) {
        let Some(cols) = wrap_columns else {
            self.set_active_cursor_offset_inner(offset, preferred_col);
            return;
        };
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let (clamped, coords, caret_visual, total_visual) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let buffer = tab.buffer();
            let clamped = floor_utf8_boundary(buffer, offset.min(buffer.len())).unwrap_or(0);
            let coords = cursor_coordinates(buffer, clamped).unwrap_or((1, 1));
            let v_row = visual_row_of_buffer_offset(buffer, clamped, cols, tab_width);
            let total = self.active_visual_row_count(Some(cols), tab_width);
            (clamped, coords, v_row, total)
        };
        self.unfold_line(coords.0.saturating_sub(1));
        let mut state = self.view_states.get(&view_id).copied().unwrap_or_default();
        state.offset = clamped;
        state.preferred_col = preferred_col;
        state.scroll_col = 0;
        self.cursor_line = coords.0;
        self.cursor_column = coords.1;
        scroll_into_view(
            &mut state,
            caret_visual,
            0,
            total_visual,
            self.visible_lines,
            self.visible_cols,
        );
        state.scroll_col = 0;
        self.view_states.insert(view_id, state);
    }

    /// Locks `scroll_col = 0` on the active view when soft wrap is active.
    pub(crate) fn lock_active_scroll_col_for_wrap(&mut self) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        if let Some(state) = self.view_states.get_mut(&view_id) {
            state.scroll_col = 0;
        }
    }
}

/// Reads one 0-based line without its trailing EOL, capped at `MAX_WRAP_COUNT_LINE_BYTES`.
fn read_line_bounded(buffer: &kode_buffer::TextBuffer, line_idx: u64) -> String {
    let start = buffer.line_to_offset(line_idx).unwrap_or(ByteOffset::ZERO).0;
    let end = line_end_offset(buffer, line_idx, start).min(start.saturating_add(MAX_WRAP_COUNT_LINE_BYTES));
    if end <= start {
        return String::new();
    }
    buffer
        .read_range(ByteOffset(start), ByteOffset(end))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

/// Clamps `byte_offset` backward to a valid UTF-8 boundary in `text`.
fn clamp_utf8(text: &str, byte_offset: usize) -> usize {
    let mut pos = byte_offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

/// Adjusts one inactive-view byte offset across an accepted replacement edit.
pub(super) fn shift_offset_for_edit(
    offset: u64,
    edit_start: u64,
    edit_end: u64,
    replacement_len: u64,
    edit_new_end: u64,
    old_span: u64,
    new_len: u64,
) -> u64 {
    if offset <= edit_start {
        offset
    } else if offset >= edit_end {
        if replacement_len >= old_span {
            offset.saturating_add(replacement_len - old_span)
        } else {
            offset.saturating_sub(old_span - replacement_len)
        }
    } else {
        edit_new_end
    }
    .min(new_len)
}

/// Adjusts vertical and horizontal viewport offsets using measured editor dimensions.
pub(super) fn scroll_into_view(
    state: &mut super::state::ViewCursorState,
    caret_display_row: u64,
    grapheme_col_zero: usize,
    total_display_rows: u64,
    visible_lines: u64,
    visible_cols: usize,
) {
    let lines = visible_lines.max(1);
    let cols = visible_cols.max(8);
    let line_zero = caret_display_row;
    let mut moved = false;
    if line_zero < state.scroll_line {
        state.scroll_line = line_zero;
        moved = true;
    } else if line_zero >= state.scroll_line.saturating_add(lines) {
        state.scroll_line = line_zero
            .saturating_add(1)
            .saturating_sub(lines)
            .min(total_display_rows.saturating_sub(1));
        moved = true;
    }
    if moved {
        // Line-aligned reveal uses the same unified scroll value and clears any sub-line residue.
        state.scroll_sub_line_px = 0.0;
    }
    if grapheme_col_zero < state.scroll_col {
        state.scroll_col = grapheme_col_zero;
    } else if grapheme_col_zero >= state.scroll_col.saturating_add(cols) {
        state.scroll_col = grapheme_col_zero.saturating_add(1).saturating_sub(cols);
    }
}
