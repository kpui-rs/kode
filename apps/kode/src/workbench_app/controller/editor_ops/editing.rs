// @author kongweiguang
#![deny(unsafe_code)]

//! Daily editing helpers: auto-indent, bracket pairs/skip-over, line comments, `Ctrl+D`, brackets.

#[cfg(test)]
use kode_buffer::SearchDirection;
use kode_buffer::ByteOffset;
use kode_editor::Language;
use kode_editor::editing_helpers::{
    AutoPairDecision, auto_indent_after_newline, comment_prefix_for, find_matching_bracket,
    inside_empty_pair, newline_between_brackets, plan_pair_insert, toggle_line_comments,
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
    /// Inserts a newline inheriting and extending indentation, and splits `{|}`, `(|)`, and `[|]`
    /// into 3 indented lines while preserving the active buffer's `LineEnding` (`LF` / `CRLF`).
    pub(crate) fn insert_newline_auto_indent(&mut self, tab_width: usize) -> Result<(), String> {
        let (start, end, replacement, caret_override) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document accepts text input".to_string())?;
            let buffer = tab.buffer();
            let line_ending = buffer.metadata().line_ending();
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
            let line_end = line_end_offset(buffer, pos.line, line_start);
            let before_bytes = buffer
                .read_range(ByteOffset(line_start), ByteOffset(start))
                .map_err(|error| format!("line prefix read failed: {error}"))?;
            let prefix = String::from_utf8(before_bytes).unwrap_or_default();
            let use_tabs = super::detect_buffer_uses_tabs(&prefix);
            if start == end {
                let after_end = line_end.min(end.saturating_add(4096));
                let after_bytes = buffer
                    .read_range(ByteOffset(end), ByteOffset(after_end))
                    .unwrap_or_default();
                let suffix = String::from_utf8(after_bytes).unwrap_or_default();
                if let Some((split, caret_rel)) =
                    newline_between_brackets(&prefix, &suffix, tab_width.max(1), use_tabs, line_ending)
                {
                    let caret = start.saturating_add(caret_rel as u64);
                    return self.apply_tracked_edit_with_cursor(
                        ByteOffset(start),
                        ByteOffset(end),
                        &split,
                        true,
                        Some(caret),
                    );
                }
            }
            let indent = auto_indent_after_newline(&prefix, tab_width);
            let eol = line_ending.as_str();
            let mut replacement = String::with_capacity(eol.len() + indent.len());
            replacement.push_str(eol);
            replacement.push_str(&indent);
            (ByteOffset(start), ByteOffset(end), replacement, None)
        };
        self.apply_tracked_edit_with_cursor(start, end, &replacement, true, caret_override)
    }

    /// Inserts committed text from IME as its own non-coalescing Undo step (no auto-pairs).
    pub(crate) fn replace_selection_or_insert_from_ime(
        &mut self,
        text: &str,
    ) -> Result<(), String> {
        if self.active_tab().is_none() {
            return Err("no active document accepts text input".to_string());
        }
        let state = self.active_view_state();
        let (start, end) = match state.selection_range() {
            Some((sel_start, sel_end)) => (ByteOffset(sel_start), ByteOffset(sel_end)),
            None => (ByteOffset(state.offset), ByteOffset(state.offset)),
        };
        self.apply_tracked_edit_non_coalescing(start, end, text, None)
    }

    /// Detects whether the caret sits immediately inside an empty matched pair that Backspace
    /// should double-delete (honoring Rust single-quote and quote-boundary guards).
    pub(crate) fn empty_pair_range_at_caret(&self) -> Option<(u64, u64)> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let state = self.active_view_state();
        if state.selection_range().is_some() {
            return None;
        }
        let doc_len = buffer.len();
        let caret = floor_utf8_boundary(buffer, state.offset.min(doc_len))?;
        if caret == 0 || caret >= doc_len {
            return None;
        }
        let pos = buffer.offset_to_line_col(ByteOffset(caret)).ok()?;
        let line_start = buffer.line_to_offset(pos.line).ok()?.0;
        let line_end = line_end_offset(buffer, pos.line, line_start);
        let win_start = floor_utf8_boundary(buffer, caret.saturating_sub(64).max(line_start))
            .unwrap_or(line_start);
        let win_end = floor_utf8_boundary(buffer, caret.saturating_add(64).min(line_end))
            .unwrap_or(line_end);
        let bytes = buffer
            .read_range(ByteOffset(win_start), ByteOffset(win_end))
            .ok()?;
        let slice = std::str::from_utf8(&bytes).ok()?;
        let local_caret = usize::try_from(caret.saturating_sub(win_start)).ok()?;
        let lang = Language::from_path(tab.display_path());
        if !inside_empty_pair(lang, slice, local_caret) {
            return None;
        }
        let open = slice[..local_caret].chars().next_back()?;
        let close = slice[local_caret..].chars().next()?;
        Some((
            caret.saturating_sub(open.len_utf8() as u64),
            caret.saturating_add(close.len_utf8() as u64),
        ))
    }

    /// Indents or outdents the active line or selection using explicit `MultiCursorEditOptions`.
    #[cfg(test)]
    pub(crate) fn indent_or_outdent_active_lines(
        &mut self,
        outdent: bool,
        opts: &kode_editor::multicursor::MultiCursorEditOptions,
    ) -> Result<bool, String> {
        let cmd = if outdent {
            kode_editor::multicursor::MultiCursorCommand::OutdentTab
        } else {
            kode_editor::multicursor::MultiCursorCommand::IndentTab
        };
        let _ = self.apply_multicursor_command(&cmd, opts, true)?;
        Ok(true)
    }

    /// Reads `(language, prev_char, next_char)` around the active caret for smart-pair checks.
    fn pair_context_at_caret(&self) -> Option<(Option<Language>, Option<char>, Option<char>)> {
        let tab = self.active_tab()?;
        let buffer = tab.buffer();
        let doc_len = buffer.len();
        let state = self.active_view_state();
        let caret = floor_utf8_boundary(buffer, state.offset.min(doc_len)).unwrap_or(0);
        let prev = if caret > 0 {
            let p_start = floor_utf8_boundary(buffer, caret.saturating_sub(4)).unwrap_or(0);
            buffer
                .read_range(ByteOffset(p_start), ByteOffset(caret))
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .and_then(|s| s.chars().next_back())
        } else {
            None
        };
        let next = if caret < doc_len {
            let n_end = caret.saturating_add(4).min(doc_len);
            buffer
                .read_range(ByteOffset(caret), ByteOffset(n_end))
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .and_then(|s| s.chars().next())
        } else {
            None
        };
        Some((Language::from_path(tab.display_path()), prev, next))
    }

    /// Inserts one character using `kode_editor::editing_helpers::plan_pair_insert`.
    ///
    /// Strictly disables both auto-closing and skip-over while `from_ime` is true and commits
    /// IME input via `commit_atomic_non_coalescing` so consecutive IME commits never coalesce.
    pub(crate) fn insert_char_with_pairs(
        &mut self,
        ch: char,
        from_ime: bool,
    ) -> Result<CharInsertOutcome, String> {
        let Some((language, prev_char, next_char)) = self.pair_context_at_caret() else {
            return Err("no active document accepts text input".to_string());
        };
        if from_ime {
            let mut buf = [0_u8; 4];
            let s = ch.encode_utf8(&mut buf);
            self.replace_selection_or_insert_from_ime(s)?;
            return Ok(CharInsertOutcome::Inserted);
        }
        let state = self.active_view_state();
        let selection = state.selection_range();
        let decision = plan_pair_insert(language, ch, selection.is_some(), prev_char, next_char);

        match decision {
            AutoPairDecision::SkipClosing => {
                self.set_active_cursor_offset(state.offset.saturating_add(ch.len_utf8() as u64));
                Ok(CharInsertOutcome::SkippedClosing { ch })
            }
            AutoPairDecision::InsertPair { open, close } => {
                self.apply_pair_wrap_or_insert(open, close, state.offset, selection)
            }
            AutoPairDecision::InsertLiteral => {
                let mut buf = [0_u8; 4];
                let s = ch.encode_utf8(&mut buf);
                self.replace_selection_or_insert(s)?;
                Ok(CharInsertOutcome::Inserted)
            }
        }
    }

    fn apply_pair_wrap_or_insert(
        &mut self,
        open: char,
        close: char,
        caret: u64,
        selection: Option<(u64, u64)>,
    ) -> Result<CharInsertOutcome, String> {
        if let Some((sel_start, sel_end)) = selection {
            let inner = self.active_selected_text().unwrap_or_default();
            let mut wrapped =
                String::with_capacity(inner.len() + open.len_utf8() + close.len_utf8());
            wrapped.push(open);
            wrapped.push_str(&inner);
            wrapped.push(close);
            let cursor_after =
                sel_start.saturating_add(open.len_utf8() as u64 + inner.len() as u64);
            self.apply_tracked_edit_with_cursor(
                ByteOffset(sel_start),
                ByteOffset(sel_end),
                &wrapped,
                true,
                Some(cursor_after),
            )?;
            let inner_start = sel_start.saturating_add(open.len_utf8() as u64);
            self.select_byte_range(inner_start, cursor_after);
        } else {
            let mut pair = String::with_capacity(open.len_utf8() + close.len_utf8());
            pair.push(open);
            pair.push(close);
            let cursor_between = caret.saturating_add(open.len_utf8() as u64);
            self.apply_tracked_edit_with_cursor(
                ByteOffset(caret),
                ByteOffset(caret),
                &pair,
                true,
                Some(cursor_between),
            )?;
        }
        Ok(CharInsertOutcome::AutoClosedPair { open, close })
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
    #[cfg(test)]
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

    /// Duplicates the active line or selected line range preserving the buffer's `LineEnding`.
    pub(crate) fn duplicate_active_line(&mut self) -> Result<bool, String> {
        let (insert_at, payload) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document".to_owned())?;
            let buffer = tab.buffer();
            let eol = buffer.metadata().line_ending().as_str();
            let view = self.active_view_state();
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
            (raw_end, dup)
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
