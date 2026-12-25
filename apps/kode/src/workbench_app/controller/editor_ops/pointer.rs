// @author kongweiguang
#![deny(unsafe_code)]

//! Pointer-driven editor cursor placement, word/line selection, drag extend, and horizontal scroll.

use kode_buffer::ByteOffset;
use kode_editor::editing_helpers::word_bounds_at;

use super::super::super::grapheme::offset_at_grapheme_col;
use super::super::super::util::floor_utf8_boundary;
use super::super::KodeWorkbench;
use super::super::cursor::line_end_offset;

/// Maximum byte window read around the caret on double-click word selection.
const MAX_WORD_LINE_BYTES: u64 = 16 * 1024;

impl KodeWorkbench {
    /// Moves the caret to a grapheme-safe document byte offset, optionally extending selection.
    pub(crate) fn place_cursor_at_byte(&mut self, byte_offset: u64, extend_selection: bool) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let mut state = self.active_view_state();
        if extend_selection {
            state.set_selection_from_current();
        } else {
            state.clear_selection();
        }
        let clamped = self
            .active_tab()
            .and_then(|tab| {
                let len = tab.buffer().len();
                floor_utf8_boundary(tab.buffer(), byte_offset.min(len))
            })
            .unwrap_or(0);
        self.view_states.insert(view_id, state);
        self.set_active_cursor_offset_inner(clamped, None);
    }

    /// Selects the word surrounding `byte_offset` using `kode_editor::editing_helpers::word_bounds_at`.
    pub(crate) fn select_word_at_byte(&mut self, byte_offset: u64) -> Option<(u64, u64)> {
        let range = self.word_range_for_byte(byte_offset)?;
        self.select_byte_range(range.0, range.1);
        Some(range)
    }

    /// Selects the entire physical line containing `byte_offset` (including trailing newline).
    pub(crate) fn select_line_at_byte(&mut self, byte_offset: u64) -> Option<(u64, u64)> {
        let range = self.line_selection_range_for_byte(byte_offset)?;
        self.select_byte_range(range.0, range.1);
        Some(range)
    }

    /// Extends an active drag selection from `anchor_range` to `target_byte` preserving granularity.
    ///
    /// `mode`: `0` = caret, `1` = word, `2` = line.
    pub(crate) fn extend_drag_selection_by_mode(
        &mut self,
        target_byte: u64,
        mode: u8,
        anchor_range: (u64, u64),
    ) {
        let target_range = match mode {
            1 => self
                .word_range_for_byte(target_byte)
                .unwrap_or((target_byte, target_byte)),
            2 => self
                .line_selection_range_for_byte(target_byte)
                .unwrap_or((target_byte, target_byte)),
            _ => (target_byte, target_byte),
        };
        let (anchor, focus) = if target_range.0 < anchor_range.0 {
            (anchor_range.1, target_range.0)
        } else if target_range.1 > anchor_range.1 {
            (anchor_range.0, target_range.1)
        } else {
            anchor_range
        };
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let mut state = self.active_view_state();
        state.selection_anchor = Some(anchor);
        self.view_states.insert(view_id, state);
        self.set_active_cursor_offset_inner(focus, None);
    }

    /// Maps a visual editor row/column coordinate into a document byte offset (fallback hit-test).
    #[allow(
        dead_code,
        reason = "Fallback hit-test path when EventCtx::text_hit_test returns None"
    )]
    pub(crate) fn cursor_byte_from_visual(
        &self,
        visual_row: usize,
        visual_col: usize,
    ) -> Option<u64> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let state = self.active_view_state();
        let max_line = buffer.line_count().saturating_sub(1);
        let target_line = state
            .scroll_line
            .saturating_add(visual_row as u64)
            .min(max_line);
        let line_start = buffer
            .line_to_offset(target_line)
            .unwrap_or(ByteOffset::ZERO)
            .0;
        let line_end = line_end_offset(buffer, target_line, line_start);
        let target_col = state.scroll_col.saturating_add(visual_col);
        Some(offset_at_grapheme_col(buffer, line_start, line_end, target_col).0)
    }

    /// Returns the document byte range `[line_start, line_end]` (excluding EOL) for a 1-based line.
    pub(crate) fn line_byte_range_for_view(&self, line_number_1based: u64) -> Option<(u64, u64)> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        if line_number_1based == 0 {
            return None;
        }
        let line_zero = line_number_1based - 1;
        if line_zero >= buffer.line_count() {
            return None;
        }
        let start = buffer.line_to_offset(line_zero).ok()?.0;
        let end = line_end_offset(buffer, line_zero, start);
        Some((start, end))
    }

    /// Adjusts horizontal scroll column (`Shift+Wheel`) while clamping safely at zero.
    pub(crate) fn scroll_active_horizontal(&mut self, delta_cols: i64) -> bool {
        let Some(view_id) = self.registry.active_view() else {
            return false;
        };
        let mut state = self.active_view_state();
        let prev = state.scroll_col;
        let next = if delta_cols < 0 {
            prev.saturating_sub(delta_cols.unsigned_abs() as usize)
        } else {
            prev.saturating_add(delta_cols as usize)
        };
        if next == prev {
            return false;
        }
        state.scroll_col = next;
        self.view_states.insert(view_id, state);
        true
    }

    /// Returns the horizontal-scroll UTF-8 byte offset within `line_number` (1-based).
    pub(crate) fn line_scroll_byte_offset(&self, line_number: u64) -> Option<usize> {
        let scroll_col = self.active_view_state().scroll_col;
        if scroll_col == 0 {
            return Some(0);
        }
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let line_idx = line_number.checked_sub(1)?;
        let line_start = buffer.line_to_offset(line_idx).ok()?.0;
        let line_end = line_end_offset(buffer, line_idx, line_start);
        let prefix_end = line_start
            .saturating_add((scroll_col.saturating_mul(4)) as u64)
            .min(line_end);
        let bytes = buffer
            .read_range(ByteOffset(line_start), ByteOffset(prefix_end))
            .ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let bounds = kpui::types::text_span::compute_grapheme_boundaries(&text);
        let idx = scroll_col.min(bounds.len().saturating_sub(1));
        Some(bounds[idx])
    }

    /// Computes the active 1-based cursor line and UTF-8 byte offset inside the horizontally scrolled slice.
    pub(crate) fn active_cursor_line_and_slice_byte(&self) -> Option<(u64, usize)> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let view = self.active_view_state();
        let clamped = floor_utf8_boundary(buffer, view.offset.min(buffer.len())).unwrap_or(0);
        let pos = buffer.offset_to_line_col(ByteOffset(clamped)).ok()?;
        let line_start = buffer.line_to_offset(pos.line).ok()?.0;
        let line_end = line_end_offset(buffer, pos.line, line_start);
        let slice_start = if view.scroll_col == 0 {
            line_start
        } else {
            let prefix_end = line_start
                .saturating_add((view.scroll_col.saturating_mul(4)) as u64)
                .min(line_end);
            let bytes = buffer
                .read_range(ByteOffset(line_start), ByteOffset(prefix_end))
                .ok()?;
            let text = String::from_utf8_lossy(&bytes);
            let bounds = kpui::types::text_span::compute_grapheme_boundaries(&text);
            let idx = view.scroll_col.min(bounds.len().saturating_sub(1));
            line_start.saturating_add(bounds[idx] as u64)
        };
        Some((
            pos.line.saturating_add(1),
            clamped.saturating_sub(slice_start) as usize,
        ))
    }

    /// Computes word bounds around `byte_offset` using `kode_editor::editing_helpers::word_bounds_at`.
    fn word_range_for_byte(&self, byte_offset: u64) -> Option<(u64, u64)> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let doc_len = buffer.len();
        if doc_len == 0 {
            return None;
        }
        let clamped = floor_utf8_boundary(buffer, byte_offset.min(doc_len)).unwrap_or(0);
        let pos = buffer.offset_to_line_col(ByteOffset(clamped)).ok()?;
        let line_start = buffer.line_to_offset(pos.line).ok()?.0;
        let line_end = line_end_offset(buffer, pos.line, line_start);
        if line_end <= line_start {
            return None;
        }
        let win_start = floor_utf8_boundary(
            buffer,
            clamped
                .saturating_sub(MAX_WORD_LINE_BYTES / 2)
                .max(line_start),
        )
        .unwrap_or(line_start)
        .max(line_start);
        let win_end = clamped
            .saturating_add(MAX_WORD_LINE_BYTES / 2)
            .min(line_end);
        let bytes = buffer
            .read_range(ByteOffset(win_start), ByteOffset(win_end))
            .ok()?;
        let text = String::from_utf8(bytes).ok()?;
        let local_offset = usize::try_from(clamped.clamp(win_start, win_end) - win_start).ok()?;
        let (local_s, local_e) = word_bounds_at(&text, local_offset);
        (local_s < local_e).then_some((
            win_start.saturating_add(local_s as u64),
            win_start.saturating_add(local_e as u64),
        ))
    }

    /// Computes whole-line byte bounds (including trailing `\n` / `\r\n` when present).
    fn line_selection_range_for_byte(&self, byte_offset: u64) -> Option<(u64, u64)> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let doc_len = buffer.len();
        let clamped = floor_utf8_boundary(buffer, byte_offset.min(doc_len)).unwrap_or(0);
        let pos = buffer.offset_to_line_col(ByteOffset(clamped)).ok()?;
        let line_start = buffer.line_to_offset(pos.line).ok()?.0;
        let next_line = pos.line.saturating_add(1);
        let line_end = if next_line < buffer.line_count() {
            buffer
                .line_to_offset(next_line)
                .map_or(doc_len, |off| off.0)
        } else {
            doc_len
        };
        Some((line_start, line_end))
    }
}
