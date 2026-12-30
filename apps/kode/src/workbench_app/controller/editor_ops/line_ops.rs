// @author kongweiguang
#![deny(unsafe_code)]

//! Line-move and duplicate operations preserving caret columns, selections, and atomic undo.

use kode_buffer::ByteOffset;
use kode_editor::commands::{move_lines_down, move_lines_up};

use super::super::KodeWorkbench;
use super::super::cursor::line_end_offset;
use super::history::{active_line_range, minimal_byte_diff};
use super::MAX_LINE_MOVE_BYTES;

impl KodeWorkbench {
    /// Moves the active line or selected line range up/down preserving column and selection.
    pub(super) fn move_active_lines_impl(&mut self, up: bool) -> Result<bool, String> {
        let Some(view_id) = self.registry.active_view() else {
            return Ok(false);
        };
        let Some(doc_id) = self.registry.active_document_id() else {
            return Ok(false);
        };
        let (edit_start, edit_end, replacement, new_anchor, new_head, had_selection) = {
            let Some(tab) = self.active_tab() else {
                return Ok(false);
            };
            let buffer = tab.buffer();
            if buffer.len() > MAX_LINE_MOVE_BYTES {
                return Ok(false);
            }
            let text = buffer
                .read_text()
                .map_err(|error| format!("line move read failed: {error}"))?;
            let state = self.active_view_state();
            let had_selection = state.selection_anchor.is_some_and(|a| a != state.offset);
            let old_anchor = state.selection_anchor.unwrap_or(state.offset);
            let old_head = state.offset;
            let (start_line, end_line) = active_line_range(buffer, state);
            let moved = if up {
                move_lines_up(&text, start_line, end_line)
            } else {
                move_lines_down(&text, start_line, end_line)
            };
            let Some(result) = moved else {
                return Ok(false);
            };
            let old_lines = line_starts_and_content_lens(&text);
            let new_lines = line_starts_and_content_lens(&result.text);
            let mapped_anchor =
                map_offset_after_move(&old_lines, &new_lines, &result.text, start_line, end_line, up, old_anchor);
            let mapped_head =
                map_offset_after_move(&old_lines, &new_lines, &result.text, start_line, end_line, up, old_head);
            let (start, old_end, slice) = minimal_byte_diff(&text, &result.text);
            (
                start,
                old_end,
                slice.to_owned(),
                mapped_anchor,
                mapped_head,
                had_selection,
            )
        };
        self.apply_tracked_edit_with_cursor(
            ByteOffset(edit_start),
            ByteOffset(edit_end),
            &replacement,
            true,
            Some(new_head),
        )?;
        if had_selection && new_anchor != new_head {
            let mut next_state = self.active_view_state();
            next_state.selection_anchor = Some(new_anchor);
            next_state.offset = new_head;
            next_state.preferred_col = None;
            self.view_states.insert(view_id, next_state);
            if let Some(entry) = self.undo_history.get_mut(&doc_id) {
                entry.update_last_after_view_state(view_id, next_state);
            }
            self.sync_cursor_from_active_view();
        }
        Ok(true)
    }

    /// Duplicates the active partial inline selection or the covered line block below itself.
    pub(super) fn duplicate_active_line_impl(&mut self) -> Result<bool, String> {
        let Some(view_id) = self.registry.active_view() else {
            return Err("no active view".to_owned());
        };
        let Some(doc_id) = self.registry.active_document_id() else {
            return Err("no active document".to_owned());
        };
        let (insert_at, payload, new_anchor, new_head, restore_selection) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document".to_owned())?;
            let buffer = tab.buffer();
            let eol = buffer.metadata().line_ending().as_str();
            let view = self.active_view_state();
            if let Some((sel_s, sel_e)) = view.selection_range()
                && let Ok(sel_pos) = buffer.offset_to_line_col(ByteOffset(sel_s))
                && let Ok(end_pos) = buffer.offset_to_line_col(ByteOffset(sel_e))
                && sel_pos.line == end_pos.line
            {
                let ls = buffer
                    .line_to_offset(sel_pos.line)
                    .map_err(|e| format!("line start lookup failed: {e}"))?
                    .0;
                let le = line_end_offset(buffer, sel_pos.line, ls);
                if sel_s > ls || sel_e < le {
                    let bytes = buffer
                        .read_range(ByteOffset(sel_s), ByteOffset(sel_e))
                        .map_err(|e| format!("selection read failed: {e}"))?;
                    let text = String::from_utf8(bytes).unwrap_or_default();
                    let new_end = sel_e.saturating_add(text.len() as u64);
                    (sel_e, text, sel_e, new_end, true)
                } else {
                    duplicate_line_block_plan(buffer, eol, view)?
                }
            } else {
                duplicate_line_block_plan(buffer, eol, view)?
            }
        };
        self.apply_tracked_edit_with_cursor(
            ByteOffset(insert_at),
            ByteOffset(insert_at),
            &payload,
            true,
            Some(new_head),
        )?;
        if restore_selection && new_anchor != new_head {
            let mut next_state = self.active_view_state();
            next_state.selection_anchor = Some(new_anchor);
            next_state.offset = new_head;
            next_state.preferred_col = None;
            self.view_states.insert(view_id, next_state);
            if let Some(entry) = self.undo_history.get_mut(&doc_id) {
                entry.update_last_after_view_state(view_id, next_state);
            }
            self.sync_cursor_from_active_view();
        }
        Ok(true)
    }
}

/// Computes `(insert_at, payload, new_anchor, new_head, restore_selection)` for line duplication.
fn duplicate_line_block_plan(
    buffer: &kode_buffer::TextBuffer,
    eol: &str,
    view: super::super::cursor::ViewCursorState,
) -> Result<(u64, String, u64, u64, bool), String> {
    let (start_line, end_line) = active_line_range(buffer, view);
    let block_start = buffer
        .line_to_offset(start_line)
        .map_err(|e| format!("line start lookup failed: {e}"))?
        .0;
    let end_line_start = buffer
        .line_to_offset(end_line)
        .map_err(|e| format!("end line start lookup failed: {e}"))?
        .0;
    let raw_end = line_end_offset(buffer, end_line, end_line_start);
    let bytes = buffer
        .read_range(ByteOffset(block_start), ByteOffset(raw_end))
        .map_err(|e| format!("line read failed: {e}"))?;
    let text = String::from_utf8(bytes).unwrap_or_default();
    let mut dup = String::with_capacity(eol.len() + text.len());
    dup.push_str(eol);
    dup.push_str(&text);
    let copy_start = raw_end.saturating_add(eol.len() as u64);
    let copy_end = copy_start.saturating_add(text.len() as u64);
    if view.selection_range().is_some() {
        Ok((raw_end, dup, copy_start, copy_end, true))
    } else {
        let rel = view
            .offset
            .saturating_sub(block_start)
            .min(text.len() as u64);
        let new_caret = copy_start.saturating_add(rel);
        Ok((raw_end, dup, new_caret, new_caret, false))
    }
}

/// Returns `(line_start_byte, content_len_without_eol)` for each logical line in `text`.
fn line_starts_and_content_lens(text: &str) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut start = 0_usize;
    for segment in text.split('\n') {
        let raw_end = start.saturating_add(segment.len());
        let content_end = if segment.ends_with('\r') {
            raw_end.saturating_sub(1)
        } else {
            raw_end
        };
        out.push((start as u64, content_end.saturating_sub(start) as u64));
        start = raw_end.saturating_add(1);
    }
    out
}

/// Maps one pre-move byte offset to its corresponding position after moving `[start_line..=end_line]`.
fn map_offset_after_move(
    old_lines: &[(u64, u64)],
    new_lines: &[(u64, u64)],
    new_text: &str,
    start_line: u64,
    end_line: u64,
    up: bool,
    offset: u64,
) -> u64 {
    let line_idx = old_lines
        .partition_point(|&(start, _)| start <= offset)
        .saturating_sub(1) as u64;
    let (old_start, _old_len) = old_lines.get(line_idx as usize).copied().unwrap_or((0, 0));
    let rel = offset.saturating_sub(old_start);
    let target_line = if line_idx >= start_line && line_idx <= end_line {
        if up {
            line_idx.saturating_sub(1)
        } else {
            line_idx.saturating_add(1)
        }
    } else if line_idx == end_line.saturating_add(1) && rel == 0 {
        let shifted = if up {
            end_line
        } else {
            end_line.saturating_add(2)
        };
        return new_lines
            .get(shifted as usize)
            .map_or(new_text.len() as u64, |&(s, _)| s);
    } else {
        line_idx
    };
    let Some(&(new_start, new_len)) = new_lines.get(target_line as usize) else {
        return new_text.len() as u64;
    };
    let raw = new_start.saturating_add(rel.min(new_len));
    let mut clamped = (raw as usize).min(new_text.len());
    while clamped > 0 && !new_text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    clamped as u64
}
