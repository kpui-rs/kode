// @author kongweiguang
#![deny(unsafe_code)]

//! Daily editing helpers: auto-indent, bracket pairs/skip-over, line comments, `Ctrl+D`, brackets.

use kode_buffer::{ByteOffset, SearchDirection};
use kode_editor::Language;
use kode_editor::editing_helpers::{
    auto_indent_after_newline, closing_pair_for, comment_prefix_for, find_matching_bracket,
    toggle_line_comments,
};

use super::super::super::util::floor_utf8_boundary;
use super::super::KodeWorkbench;
use super::super::cursor::line_end_offset;
use super::active_line_range;
use super::history::minimal_byte_diff;

/// Maximum local window scanned on each side of the caret for bracket matching.
const MAX_BRACKET_WINDOW_BYTES: u64 = 16 * 1024;
/// Maximum document bytes scanned for whole-line comment toggling.
const MAX_COMMENT_DOC_BYTES: u64 = 2 * 1024 * 1024;

/// Outcome of inserting a single character with optional auto-closing pairs and skip-over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CharInsertOutcome {
    Inserted,
    AutoClosedPair { open: char, close: char },
    SkippedClosing { ch: char },
}

impl KodeWorkbench {
    /// Inserts a newline inheriting and extending indentation via `auto_indent_after_newline`.
    pub(crate) fn insert_newline_auto_indent(&mut self, tab_width: usize) -> Result<(), String> {
        let (start, end, replacement) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document accepts text input".to_string())?;
            let buffer = tab.buffer();
            let state = self.active_view_state();
            let (start, end) = state
                .selection_range()
                .unwrap_or((state.offset, state.offset));
            let pos = buffer
                .offset_to_line_col(ByteOffset(start))
                .map_err(|error| format!("cursor position lookup failed: {error}"))?;
            let line_start = buffer
                .line_to_offset(pos.line)
                .map_err(|error| format!("line start lookup failed: {error}"))?
                .0;
            let bytes = buffer
                .read_range(ByteOffset(line_start), ByteOffset(start))
                .map_err(|error| format!("line prefix read failed: {error}"))?;
            let prefix = String::from_utf8(bytes).unwrap_or_default();
            let indent = auto_indent_after_newline(&prefix, tab_width);
            let mut replacement = String::with_capacity(1 + indent.len());
            replacement.push('\n');
            replacement.push_str(&indent);
            (ByteOffset(start), ByteOffset(end), replacement)
        };
        self.apply_tracked_edit_with_cursor(start, end, &replacement, true, None)
    }

    /// Inserts one character with bracket auto-close and skip-over.
    ///
    /// Strictly disables both auto-closing and skip-over while `ime_composing` is true so
    /// preedit text and IME commits are never duplicated or swallowed.
    pub(crate) fn insert_char_with_pairs(
        &mut self,
        ch: char,
        ime_composing: bool,
    ) -> Result<CharInsertOutcome, String> {
        if self.active_tab().is_none() {
            return Err("no active document accepts text input".to_string());
        }
        if ime_composing {
            let mut buf = [0_u8; 4];
            let s = ch.encode_utf8(&mut buf);
            self.replace_selection_or_insert(s)?;
            return Ok(CharInsertOutcome::Inserted);
        }
        let state = self.active_view_state();
        let selection = state.selection_range();

        // Skip over an existing matching closing delimiter when caret is collapsed.
        if selection.is_none() && is_closing_delimiter(ch) {
            let next_char = self.active_tab().and_then(|tab| {
                let buffer = tab.buffer();
                let doc_len = buffer.len();
                if state.offset >= doc_len {
                    return None;
                }
                let end = state.offset.saturating_add(4).min(doc_len);
                let bytes = buffer
                    .read_range(ByteOffset(state.offset), ByteOffset(end))
                    .ok()?;
                let text = std::str::from_utf8(&bytes).ok()?;
                text.chars().next()
            });
            if next_char == Some(ch) {
                self.set_active_cursor_offset(state.offset.saturating_add(ch.len_utf8() as u64));
                return Ok(CharInsertOutcome::SkippedClosing { ch });
            }
        }

        if let Some(close) = closing_pair_for(ch) {
            let (start, end) = selection.unwrap_or((state.offset, state.offset));
            if let Some((sel_start, sel_end)) = selection {
                let inner = self.active_selected_text().unwrap_or_default();
                let mut wrapped =
                    String::with_capacity(inner.len() + ch.len_utf8() + close.len_utf8());
                wrapped.push(ch);
                wrapped.push_str(&inner);
                wrapped.push(close);
                let cursor_after =
                    sel_start.saturating_add(ch.len_utf8() as u64 + inner.len() as u64);
                self.apply_tracked_edit_with_cursor(
                    ByteOffset(sel_start),
                    ByteOffset(sel_end),
                    &wrapped,
                    true,
                    Some(cursor_after),
                )?;
                // Preserve inner selection so chained surround (`foo` -> `(` -> `"`) works.
                let inner_start = sel_start.saturating_add(ch.len_utf8() as u64);
                self.select_byte_range(inner_start, cursor_after);
                return Ok(CharInsertOutcome::AutoClosedPair { open: ch, close });
            }
            let mut pair = String::with_capacity(ch.len_utf8() + close.len_utf8());
            pair.push(ch);
            pair.push(close);
            let cursor_between = start.saturating_add(ch.len_utf8() as u64);
            self.apply_tracked_edit_with_cursor(
                ByteOffset(start),
                ByteOffset(end),
                &pair,
                true,
                Some(cursor_between),
            )?;
            return Ok(CharInsertOutcome::AutoClosedPair { open: ch, close });
        }

        let mut buf = [0_u8; 4];
        let s = ch.encode_utf8(&mut buf);
        self.replace_selection_or_insert(s)?;
        Ok(CharInsertOutcome::Inserted)
    }

    /// Toggles line comments across the active line or selected line range as one undo step.
    pub(crate) fn toggle_line_comment_active(&mut self) -> Result<bool, String> {
        let (edit_start, edit_end, replacement) = {
            let Some(tab) = self.active_tab() else {
                return Ok(false);
            };
            let buffer = tab.buffer();
            if buffer.len() > MAX_COMMENT_DOC_BYTES {
                return Ok(false);
            }
            let language = Language::from_path(tab.display_path());
            let Some((prefix, suffix)) = comment_prefix_for(language) else {
                return Ok(false);
            };
            let state = self.active_view_state();
            let (start_line, end_line) = active_line_range(buffer, state);
            let range_start = buffer
                .line_to_offset(start_line)
                .map_err(|error| format!("line start lookup failed: {error}"))?
                .0;
            let range_end = line_end_offset(
                buffer,
                end_line,
                buffer
                    .line_to_offset(end_line)
                    .map_err(|error| format!("end line lookup failed: {error}"))?
                    .0,
            );
            let bytes = buffer
                .read_range(ByteOffset(range_start), ByteOffset(range_end))
                .map_err(|error| format!("comment range read failed: {error}"))?;
            let original = String::from_utf8(bytes).map_err(|error| {
                let msg = error.to_string();
                crate::workbench_app::i18n::tr_args(
                    "editor-err-invalid-utf8",
                    &[("err", kode_core::i18n::ArgValue::Str(&msg))],
                )
            })?;
            let lines: Vec<&str> = original.split('\n').collect();
            let had_cr: Vec<bool> = lines.iter().map(|l| l.ends_with('\r')).collect();
            let stripped: Vec<&str> = lines
                .iter()
                .map(|l| l.strip_suffix('\r').unwrap_or(l))
                .collect();
            let toggled = toggle_line_comments(&stripped, prefix, suffix);
            let mut rebuilt = String::with_capacity(original.len() + toggled.len() * 4);
            for (idx, line) in toggled.iter().enumerate() {
                if idx > 0 {
                    rebuilt.push('\n');
                }
                rebuilt.push_str(line);
                if had_cr.get(idx).copied().unwrap_or(false) {
                    rebuilt.push('\r');
                }
            }
            if rebuilt == original {
                return Ok(false);
            }
            let (diff_s, diff_e, diff_slice) = minimal_byte_diff(&original, &rebuilt);
            (
                range_start.saturating_add(diff_s),
                range_start.saturating_add(diff_e),
                diff_slice.to_owned(),
            )
        };
        self.apply_tracked_edit_with_cursor(
            ByteOffset(edit_start),
            ByteOffset(edit_end),
            &replacement,
            true,
            None,
        )?;
        Ok(true)
    }

    /// `Alt+J`: selects the word at the caret, or jumps selection to the next occurrence.
    pub(crate) fn select_next_occurrence(&mut self) -> Result<Option<(u64, u64)>, String> {
        let state = self.active_view_state();
        let Some((sel_start, sel_end)) = state.selection_range() else {
            return Ok(self.select_word_at_byte(state.offset));
        };
        let Some(selected) = self.active_selected_text() else {
            return Ok(None);
        };
        if selected.is_empty() {
            return Ok(None);
        }
        let found = self.find_in_active(&selected, true, sel_end, SearchDirection::Forward);
        if let Some((start, end, _, _)) = found {
            if start == sel_start && end == sel_end {
                return Ok(Some((start, end)));
            }
            self.select_byte_range(start, end);
            return Ok(Some((start, end)));
        }
        Ok(None)
    }

    /// `Ctrl+D` (`IntelliJ` IDEA default): duplicates the active line as one atomic Undo edit.
    pub(crate) fn duplicate_active_line(&mut self) -> Result<bool, String> {
        let (insert_at, payload) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document".to_owned())?;
            let buffer = tab.buffer();
            let view = self.active_view_state();
            let doc_len = buffer.len();
            let pos = buffer
                .offset_to_line_col(ByteOffset(view.offset.min(doc_len)))
                .map_err(|e| format!("cursor position lookup failed: {e}"))?;
            let line_start = buffer
                .line_to_offset(pos.line)
                .map_err(|e| format!("line start lookup failed: {e}"))?
                .0;
            let raw_end = line_end_offset(buffer, pos.line, line_start);
            let bytes = buffer
                .read_range(ByteOffset(line_start), ByteOffset(raw_end))
                .map_err(|e| format!("line read failed: {e}"))?;
            let text = String::from_utf8(bytes).unwrap_or_default();
            let line_clean = text.strip_suffix('\n').unwrap_or(&text);
            let mut dup = String::with_capacity(line_clean.len() + 1);
            dup.push('\n');
            dup.push_str(line_clean);
            let end_without_nl = if text.ends_with('\n') {
                raw_end.saturating_sub(1)
            } else {
                raw_end
            };
            (end_without_nl, dup)
        };
        self.apply_tracked_edit_with_cursor(
            ByteOffset(insert_at),
            ByteOffset(insert_at),
            &payload,
            true,
            Some(insert_at.saturating_add(payload.len() as u64)),
        )?;
        Ok(true)
    }

    /// Returns the active document UTF-8 text (bounded by `MAX_LINE_MOVE_BYTES`) for Ex `:s`.
    pub(crate) fn active_buffer_text(&self) -> Result<String, String> {
        let tab = self
            .active_tab()
            .ok_or_else(|| "no active document".to_owned())?;
        if tab.buffer().len() > super::MAX_LINE_MOVE_BYTES {
            return Err("file exceeds 1 MiB Ex substitute limit".to_owned());
        }
        tab.buffer()
            .read_text()
            .map_err(|error| format!("failed to read active buffer: {error}"))
    }

    /// Returns the 1-based cursor line index used by Ex commands (`:s`, `:<line>`).
    pub(crate) const fn cursor_line_1based(&self) -> usize {
        if self.cursor_line == 0 {
            1
        } else {
            self.cursor_line as usize
        }
    }

    /// Deletes the active line (or selected lines) as one atomic Undo transaction (`dd`).
    pub(crate) fn delete_active_lines(&mut self) -> Result<bool, String> {
        let (start, end) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document".to_owned())?;
            let buffer = tab.buffer();
            let doc_len = buffer.len();
            if doc_len == 0 {
                return Ok(false);
            }
            let view = self.active_view_state();
            let (sel_s, sel_e) = view.selection_range().unwrap_or((view.offset, view.offset));
            let line_s = buffer
                .offset_to_line_col(ByteOffset(sel_s.min(doc_len)))
                .map(|lc| lc.line)
                .unwrap_or(0);
            let line_e = buffer
                .offset_to_line_col(ByteOffset(sel_e.min(doc_len)))
                .map(|lc| lc.line)
                .unwrap_or(line_s);
            let byte_s = buffer.line_to_offset(line_s).unwrap_or(ByteOffset(0)).0;
            let total_lines = buffer.line_count();
            let byte_e = if line_e + 1 < total_lines {
                buffer
                    .line_to_offset(line_e + 1)
                    .unwrap_or(ByteOffset(doc_len))
                    .0
            } else {
                doc_len
            };
            (byte_s, byte_e)
        };
        if start == end {
            return Ok(false);
        }
        self.apply_tracked_edit_with_cursor(
            ByteOffset(start),
            ByteOffset(end),
            "",
            true,
            Some(start),
        )?;
        Ok(true)
    }

    /// Finds the matching `()`, `[]`, or `{}` bracket pair adjacent to the active caret.
    #[allow(
        dead_code,
        reason = "Passed into EditorOverlayInput::bracket_pair by Integration Owner"
    )]
    pub(crate) fn matching_bracket_for_active(&self) -> Option<(u64, u64)> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let doc_len = buffer.len();
        if doc_len == 0 {
            return None;
        }
        let caret = floor_utf8_boundary(buffer, self.active_view_state().offset.min(doc_len))?;
        let win_start = floor_utf8_boundary(buffer, caret.saturating_sub(MAX_BRACKET_WINDOW_BYTES))
            .unwrap_or(0);
        let win_end = floor_utf8_boundary(
            buffer,
            caret.saturating_add(MAX_BRACKET_WINDOW_BYTES).min(doc_len),
        )
        .unwrap_or(doc_len);
        let bytes = buffer
            .read_range(ByteOffset(win_start), ByteOffset(win_end))
            .ok()?;
        let text = std::str::from_utf8(&bytes).ok()?;
        let local_caret = usize::try_from(caret.saturating_sub(win_start)).ok()?;
        let (open_local, close_local) = find_matching_bracket(text, local_caret)?;
        Some((
            win_start.saturating_add(open_local as u64),
            win_start.saturating_add(close_local as u64),
        ))
    }
}

/// Returns whether `ch` is a closing delimiter eligible for skip-over typing.
const fn is_closing_delimiter(ch: char) -> bool {
    matches!(ch, ')' | ']' | '}' | '"' | '\'')
}
