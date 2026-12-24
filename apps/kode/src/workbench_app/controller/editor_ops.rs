// @author kongweiguang
#![deny(unsafe_code)]

//! Daily editor operations: selection replacement, delete forward, undo/redo, bounded find,
//! mouse hit-testing, word selection, line moves, and safe auto-save.

#[cfg(test)]
mod search;

use kode_buffer::{BufferError, ByteOffset, EditTransaction, UndoTree};
#[cfg(test)]
use kode_buffer::{SearchDirection, TextBuffer};
#[cfg(test)]
use kode_core::services::DocumentId;
#[cfg(test)]
use kode_editor::commands::{move_lines_down, move_lines_up};

#[cfg(test)]
use self::search::{collect_bounded_matches, word_range_at};
#[cfg(test)]
use super::super::grapheme::{next_editing_boundary, offset_at_grapheme_col};
#[cfg(test)]
use super::super::util::floor_utf8_boundary;
use super::KodeWorkbench;
#[cfg(test)]
use super::cursor::line_end_offset;

/// Maximum document bytes eligible for whole-buffer `kode_editor::commands` line moves.
#[cfg(test)]
const MAX_LINE_MOVE_BYTES: u64 = 1024 * 1024;

/// Per-document undo tree paired with lockstep before/after cursor offsets.
#[derive(Debug, Default)]
pub(super) struct DocumentUndoState {
    tree: UndoTree,
    #[cfg(test)]
    undo_cursors: Vec<(u64, u64)>,
    #[cfg(test)]
    redo_cursors: Vec<(u64, u64)>,
}

impl KodeWorkbench {
    /// Applies one replacement edit through the active document's `UndoTree` and refreshes views.
    pub(super) fn apply_tracked_edit(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
        break_coalescing: bool,
    ) -> Result<(), String> {
        let document_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "there is no active document".to_string())?;
        let before_offset = self.active_view_state().offset;
        let (next_offset, file_backed) = {
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            let buffer = tab.buffer_mut();
            let entry = self.undo_history.entry(document_id).or_default();
            if break_coalescing {
                entry.tree.break_coalescing();
            }
            let prev_depth = entry.tree.undo_depth();
            let tx = EditTransaction::single(buffer.revision(), start, end, replacement);
            let mut reset_history = false;
            match entry.tree.apply(buffer, tx) {
                Ok(()) => {}
                Err(BufferError::StaleHistory) => {
                    let mut fresh = UndoTree::new();
                    let retry_tx =
                        EditTransaction::single(buffer.revision(), start, end, replacement);
                    fresh
                        .apply(buffer, retry_tx)
                        .map_err(|error| format!("document edit was rejected: {error}"))?;
                    entry.tree = fresh;
                    reset_history = true;
                }
                Err(error) => return Err(format!("document edit was rejected: {error}")),
            }
            let next_offset = start
                .0
                .saturating_add(replacement.len() as u64)
                .min(tab.buffer().len());
            #[cfg(test)]
            record_cursor_transition(entry, prev_depth, reset_history, before_offset, next_offset);
            #[cfg(not(test))]
            let _ = (prev_depth, reset_history, before_offset);
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            let file_backed = tab.buffer().metadata().path().is_some();
            (next_offset, file_backed)
        };
        self.transform_views_for_edit(document_id, start.0, end.0, replacement.len() as u64);
        self.set_active_cursor_offset(next_offset);
        if file_backed {
            self.git_refresh_dirty = true;
        }
        Ok(())
    }

    /// Deletes the active selection or the single CRLF/grapheme cluster after the caret.
    #[cfg(test)]
    pub(crate) fn delete_forward_at_cursor(&mut self) -> Result<bool, String> {
        let (start, end) = {
            let Some(tab) = self.active_tab() else {
                return Ok(false);
            };
            let state = self.active_view_state();
            if let Some((sel_start, sel_end)) = state.selection_range() {
                (ByteOffset(sel_start), ByteOffset(sel_end))
            } else {
                let current = state.offset;
                let doc_len = tab.buffer().len();
                if current >= doc_len {
                    return Ok(false);
                }
                let next = next_editing_boundary(tab.buffer(), current, doc_len);
                (ByteOffset(current), ByteOffset(next))
            }
        };
        self.apply_tracked_edit(start, end, "", true)?;
        self.clear_active_selection();
        Ok(true)
    }

    /// Replaces the active selection (when non-empty) or inserts `text` at the caret atomically.
    pub(crate) fn replace_selection_or_insert(&mut self, text: &str) -> Result<(), String> {
        if self.active_tab().is_none() {
            return Err("no active document accepts text input".to_string());
        }
        let state = self.active_view_state();
        let (start, end, had_selection) = match state.selection_range() {
            Some((sel_start, sel_end)) => (ByteOffset(sel_start), ByteOffset(sel_end), true),
            None => (ByteOffset(state.offset), ByteOffset(state.offset), false),
        };
        self.apply_tracked_edit(start, end, text, had_selection)?;
        self.clear_active_selection();
        Ok(())
    }

    /// Reverts the newest undo entry for the active document and refreshes editor/LSP state.
    #[cfg(test)]
    pub(crate) fn undo_active(&mut self) -> Result<bool, String> {
        self.apply_history_step(true)
    }

    /// Reapplies the newest undone entry for the active document and refreshes editor/LSP state.
    #[cfg(test)]
    pub(crate) fn redo_active(&mut self) -> Result<bool, String> {
        self.apply_history_step(false)
    }

    /// Shared undo/redo execution path keeping cursor clamping and projections synchronized.
    #[cfg(test)]
    fn apply_history_step(&mut self, is_undo: bool) -> Result<bool, String> {
        let Some(document_id) = self.registry.active_document_id() else {
            return Ok(false);
        };
        let (changed, restored_cursor, file_backed) = {
            let Some(entry) = self.undo_history.get_mut(&document_id) else {
                return Ok(false);
            };
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            let result = if is_undo {
                entry.tree.undo(tab.buffer_mut())
            } else {
                entry.tree.redo(tab.buffer_mut())
            };
            let changed = result.map_err(|error| {
                let verb = if is_undo { "undo" } else { "redo" };
                format!("document {verb} failed: {error}")
            })?;
            let restored_cursor = if changed {
                self.editor.refresh(tab)?;
                let grammar_generation = self.editor.grammar_generation();
                self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
                pop_cursor_transition(entry, is_undo)
            } else {
                None
            };
            (
                changed,
                restored_cursor,
                tab.buffer().metadata().path().is_some(),
            )
        };
        if changed {
            self.clamp_views_for_document(document_id);
            if let Some(offset) = restored_cursor {
                self.set_active_cursor_offset(offset);
            }
            self.clear_active_selection();
            self.sync_cursor_from_active_view();
            if file_backed {
                self.git_refresh_dirty = true;
            }
        }
        Ok(changed)
    }

    /// Clamps every view's cursor and selection anchor to valid UTF-8 boundaries of `document_id`.
    #[cfg(test)]
    fn clamp_views_for_document(&mut self, document_id: DocumentId) {
        let Some(doc) = self.registry.document(document_id) else {
            return;
        };
        let buffer = doc.buffer();
        let doc_len = buffer.len();
        for view_id in self.registry.views_for_document(document_id) {
            if let Some(state) = self.view_states.get_mut(&view_id) {
                state.offset = floor_utf8_boundary(buffer, state.offset.min(doc_len)).unwrap_or(0);
                state.selection_anchor = state
                    .selection_anchor
                    .map(|anchor| floor_utf8_boundary(buffer, anchor.min(doc_len)).unwrap_or(0));
                state.preferred_col = None;
            }
        }
    }

    /// Selects the entire active document (`selection_anchor = Some(0)`, `offset = len`).
    #[cfg(test)]
    pub(crate) fn select_all_active(&mut self) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let doc_len = self.active_tab().map_or(0, |tab| tab.buffer().len());
        let mut state = self.active_view_state();
        state.selection_anchor = Some(0);
        state.offset = doc_len;
        state.preferred_col = None;
        self.view_states.insert(view_id, state);
        self.sync_cursor_from_active_view();
    }

    /// Searches the active buffer with bounded chunked scans and returns
    /// `(match_start, match_end, active_index, total_count)`.
    #[cfg(test)]
    pub(crate) fn find_in_active(
        &self,
        query: &str,
        case_sensitive: bool,
        from_offset: u64,
        direction: SearchDirection,
    ) -> Option<(u64, u64, usize, usize)> {
        if query.is_empty() {
            return None;
        }
        let tab = self.active_tab()?;
        let matches = collect_bounded_matches(tab.buffer(), query, case_sensitive);
        if matches.is_empty() {
            return None;
        }
        let total = matches.len();
        let active_index = match direction {
            SearchDirection::Forward => matches
                .iter()
                .position(|&(start, _)| start >= from_offset)
                .unwrap_or(0),
            SearchDirection::Backward => matches
                .iter()
                .rposition(|&(start, _)| start < from_offset)
                .unwrap_or(total - 1),
        };
        let (start, end) = matches[active_index];
        Some((start, end, active_index, total))
    }

    /// Maps a visual editor row/column click into a grapheme-safe cursor offset.
    #[cfg(test)]
    pub(crate) fn click_to_cursor(
        &mut self,
        visual_row: usize,
        visual_col: usize,
        extend_selection: bool,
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
        let target_offset = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let buffer = tab.buffer();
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
            offset_at_grapheme_col(buffer, line_start, line_end, target_col).0
        };
        self.view_states.insert(view_id, state);
        self.set_active_cursor_offset_inner(target_offset, None);
    }

    /// Selects the word (or non-whitespace run) surrounding the active caret on its line.
    #[cfg(test)]
    pub(crate) fn select_word_at_cursor(&mut self) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let range = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            word_range_at(tab.buffer(), self.active_view_state().offset)
        };
        let Some((start, end)) = range else {
            return;
        };
        let mut state = self.active_view_state();
        state.selection_anchor = Some(start);
        state.offset = end;
        state.preferred_col = None;
        self.view_states.insert(view_id, state);
        self.sync_cursor_from_active_view();
    }

    /// Moves the active line or selected line range up by one line using `kode_editor::commands`.
    #[cfg(test)]
    pub(crate) fn move_active_lines_up(&mut self) -> Result<bool, String> {
        self.move_active_lines(true)
    }

    /// Moves the active line or selected line range down by one line using `kode_editor::commands`.
    #[cfg(test)]
    pub(crate) fn move_active_lines_down(&mut self) -> Result<bool, String> {
        self.move_active_lines(false)
    }

    /// Shared implementation for moving lines up or down within bounded document size.
    #[cfg(test)]
    fn move_active_lines(&mut self, up: bool) -> Result<bool, String> {
        let (doc_len, new_text, new_cursor) = {
            let Some(tab) = self.active_tab() else {
                return Ok(false);
            };
            let buffer = tab.buffer();
            let doc_len = buffer.len();
            if doc_len > MAX_LINE_MOVE_BYTES {
                return Ok(false);
            }
            let text = buffer
                .read_text()
                .map_err(|error| format!("line move read failed: {error}"))?;
            let state = self.active_view_state();
            let (start_line, end_line) = active_line_range(buffer, state);
            let moved = if up {
                move_lines_up(&text, start_line, end_line)
            } else {
                move_lines_down(&text, start_line, end_line)
            };
            let Some(result) = moved else {
                return Ok(false);
            };
            (doc_len, result.text, result.cursor_byte.0)
        };
        self.apply_tracked_edit(ByteOffset(0), ByteOffset(doc_len), &new_text, true)?;
        self.clear_active_selection();
        self.set_active_cursor_offset(new_cursor);
        Ok(true)
    }

    /// Saves dirty file-backed documents silently, skipping Welcome and Untitled tabs.
    #[cfg(test)]
    pub(crate) fn auto_save_dirty_file_backed(&mut self) -> Result<usize, String> {
        let targets: Vec<(DocumentId, kode_core::services::ResourceId)> = self
            .registry
            .documents()
            .filter(|entry| entry.buffer().is_dirty() && entry.buffer().metadata().path().is_some())
            .map(|entry| (entry.document_id(), entry.resource_id()))
            .collect();
        let mut saved = 0_usize;
        for (doc_id, resource_id) in targets {
            let outcome = {
                let tab = self
                    .registry
                    .document_mut(doc_id)
                    .ok_or_else(|| "dirty document state is unavailable".to_string())?;
                tab.buffer_mut()
                    .save()
                    .map_err(|error| format!("auto-save failed: {error}"))?
            };
            self.record_save_outcome(doc_id, resource_id, &outcome);
            saved = saved.saturating_add(1);
        }
        Ok(saved)
    }
}

/// Computes the 0-based inclusive line range targeted by a line-move command.
#[cfg(test)]
fn active_line_range(buffer: &TextBuffer, state: super::cursor::ViewCursorState) -> (u64, u64) {
    let Some((sel_start, sel_end)) = state.selection_range() else {
        let line = buffer
            .offset_to_line_col(ByteOffset(state.offset))
            .map_or(0, |pos| pos.line);
        return (line, line);
    };
    let start_line = buffer
        .offset_to_line_col(ByteOffset(sel_start))
        .map_or(0, |pos| pos.line);
    let end_pos = buffer.offset_to_line_col(ByteOffset(sel_end)).ok();
    let end_line = match end_pos {
        Some(pos) if pos.line > start_line && pos.byte_column == 0 => pos.line - 1,
        Some(pos) => pos.line,
        None => start_line,
    };
    (start_line, end_line)
}

/// Keeps per-entry cursor history aligned with `UndoTree` push, coalesce, and reset transitions.
#[cfg(test)]
fn record_cursor_transition(
    entry: &mut DocumentUndoState,
    prev_depth: usize,
    reset_history: bool,
    before_offset: u64,
    after_offset: u64,
) {
    if reset_history {
        entry.undo_cursors.clear();
        entry.redo_cursors.clear();
        entry.undo_cursors.push((before_offset, after_offset));
        return;
    }
    entry.redo_cursors.clear();
    if entry.tree.undo_depth() > prev_depth {
        entry.undo_cursors.push((before_offset, after_offset));
    } else if let Some(last) = entry.undo_cursors.last_mut() {
        last.1 = after_offset;
    }
}

/// Transfers one `(before, after)` cursor pair between undo and redo stacks on history step.
#[cfg(test)]
fn pop_cursor_transition(entry: &mut DocumentUndoState, is_undo: bool) -> Option<u64> {
    if is_undo {
        let pair = entry.undo_cursors.pop()?;
        entry.redo_cursors.push(pair);
        Some(pair.0)
    } else {
        let pair = entry.redo_cursors.pop()?;
        entry.undo_cursors.push(pair);
        Some(pair.1)
    }
}

#[cfg(test)]
mod tests;
