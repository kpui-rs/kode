// @author kongweiguang
#![deny(unsafe_code)]

//! Daily editor operations: selection replacement, delete forward, undo/redo, bounded find,
//! mouse hit-testing, word selection, line moves, and safe auto-save.

mod edit_actions;
mod editing;
mod gesture_scroll;
mod history;
mod persistence;
mod pointer;
mod search;
mod search_scan;
#[cfg(test)]
mod wp_p7_6c_tests;

#[cfg(test)]
pub(crate) use self::editing::CharInsertOutcome;
#[cfg(test)]
pub(crate) use self::search::FindOptions;

use kode_buffer::{
    BufferError, ByteOffset, EditTransaction, SearchDirection, TextBuffer, UndoTree,
};
use kode_core::services::DocumentId;
use kode_editor::commands::{move_lines_down, move_lines_up};

pub(super) use self::history::DocumentUndoState;
use self::history::{CursorHistoryEntry, minimal_byte_diff};
use self::search::collect_bounded_matches;
#[cfg(test)]
use self::search::word_range_at;
use super::super::grapheme::next_editing_boundary;
#[cfg(test)]
use super::super::grapheme::offset_at_grapheme_col;
use super::super::util::floor_utf8_boundary;
use super::KodeWorkbench;
#[cfg(test)]
use super::cursor::line_end_offset;

/// Maximum document bytes eligible for whole-buffer `kode_editor::commands` line moves.
const MAX_LINE_MOVE_BYTES: u64 = 1024 * 1024;

impl KodeWorkbench {
    /// Returns the active document view identity and buffer revision for async validation.
    pub(crate) fn active_document_identity(&self) -> Option<(kode_core::services::ViewId, u64)> {
        let view_id = self.registry.active_view()?;
        let tab = self.active_tab()?;
        Some((view_id, tab.buffer().revision().raw()))
    }

    /// Applies one replacement edit through the active document's `UndoTree` and refreshes views.
    pub(super) fn apply_tracked_edit(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
        break_coalescing: bool,
    ) -> Result<(), String> {
        self.apply_tracked_edit_with_cursor(start, end, replacement, break_coalescing, None)
    }

    /// Applies one replacement edit while recording an explicit post-edit caret when supplied.
    pub(super) fn apply_tracked_edit_with_cursor(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
        break_coalescing: bool,
        final_cursor_override: Option<u64>,
    ) -> Result<(), String> {
        let document_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "there is no active document".to_string())?;
        let before_offset = self.active_view_state().offset;
        let before_views = self.capture_views_for_document(document_id);
        let (next_offset, file_backed, prev_depth, reset_history) = {
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            let buffer = tab.buffer_mut();
            let entry = self.undo_history.entry(document_id).or_default();
            if break_coalescing {
                entry.tree.break_coalescing();
                entry.seal_merge();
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
            let next_offset = final_cursor_override
                .unwrap_or_else(|| start.0.saturating_add(replacement.len() as u64))
                .min(tab.buffer().len());
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            let file_backed = tab.buffer().metadata().path().is_some();
            (next_offset, file_backed, prev_depth, reset_history)
        };
        self.transform_views_for_edit(document_id, start.0, end.0, replacement.len() as u64);
        // Always finalize the active view's selection before capturing `after_views` so redo
        // never resurrects a pre-edit selection inside a sibling view.
        self.clear_active_selection();
        self.set_active_cursor_offset(next_offset);
        let after_views = self.capture_views_for_document(document_id);
        let edit_new_end = start.0.saturating_add(replacement.len() as u64);
        if let Some(entry) = self.undo_history.get_mut(&document_id) {
            entry.record_grouped_edit(start.0, end.0, replacement);
            entry.record_transition(
                prev_depth,
                reset_history,
                CursorHistoryEntry {
                    before_cursor: before_offset,
                    after_cursor: next_offset,
                    edit_start: start.0,
                    edit_old_end: end.0,
                    edit_new_end,
                    before_views,
                    after_views,
                },
            );
        }
        if file_backed {
            self.git_refresh_dirty = true;
        }
        Ok(())
    }

    /// Applies one replacement edit with an explicit post-edit caret byte offset.
    pub(crate) fn edit_active_with_caret(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
        caret_offset: u64,
    ) -> Result<(), String> {
        self.apply_tracked_edit_with_cursor(start, end, replacement, true, Some(caret_offset))
    }

    /// Deletes the active selection or the single CRLF/grapheme cluster after the caret.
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
        Ok(())
    }

    /// Reverts the newest undo entry for the active document and refreshes editor/LSP state.
    pub(crate) fn undo_active(&mut self) -> Result<bool, String> { self.apply_history_step(true) }
    /// Reapplies the newest undone entry for the active document and refreshes editor/LSP state.
    pub(crate) fn redo_active(&mut self) -> Result<bool, String> { self.apply_history_step(false) }

    /// Shared undo/redo execution path keeping cursor clamping and projections synchronized.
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
                entry.pop_transition(is_undo)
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
            if let Some(restore) = restored_cursor {
                self.restore_views_for_document(document_id, &restore);
                self.clamp_views_for_document(document_id);
                self.set_active_cursor_offset(restore.cursor);
            } else {
                self.clamp_views_for_document(document_id);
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
    pub(crate) fn move_active_lines_up(&mut self) -> Result<bool, String> { self.move_active_lines(true) }
    /// Moves the active line or selected line range down by one line using `kode_editor::commands`.
    pub(crate) fn move_active_lines_down(&mut self) -> Result<bool, String> { self.move_active_lines(false) }

    /// Shared implementation for moving lines up or down within bounded document size.
    fn move_active_lines(&mut self, up: bool) -> Result<bool, String> {
        let (edit_start, edit_end, replacement, new_cursor) = {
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
            let (start, old_end, slice) = minimal_byte_diff(&text, &result.text);
            (start, old_end, slice.to_owned(), result.cursor_byte.0)
        };
        self.apply_tracked_edit_with_cursor(
            ByteOffset(edit_start),
            ByteOffset(edit_end),
            &replacement,
            true,
            Some(new_cursor),
        )?;
        Ok(true)
    }

    /// Saves dirty file-backed documents silently, refreshing or invalidating LSP on publish only.
    pub(crate) fn auto_save_dirty_file_backed(&mut self) -> Result<usize, String> {
        use kode_buffer::SaveOutcome;
        let active_doc_id = self.registry.active_document_id();
        let targets: Vec<(DocumentId, kode_core::services::ResourceId)> = self
            .registry
            .documents()
            .filter(|entry| entry.buffer().is_dirty() && entry.buffer().metadata().path().is_some())
            .map(|entry| (entry.document_id(), entry.resource_id()))
            .collect();
        let mut saved = 0_usize;
        for (doc_id, resource_id) in targets {
            let (before_gen, outcome, after_gen) = {
                let tab = self
                    .registry
                    .document_mut(doc_id)
                    .ok_or_else(|| "dirty document state is unavailable".to_string())?;
                let before_gen = tab.buffer().source_generation();
                let outcome = tab
                    .buffer_mut()
                    .save()
                    .map_err(|error| format!("auto-save failed: {error}"))?;
                let after_gen = tab.buffer().source_generation();
                (before_gen, outcome, after_gen)
            };
            let published = matches!(
                outcome,
                SaveOutcome::Committed { .. }
                    | SaveOutcome::CommittedRemapPending { .. }
                    | SaveOutcome::CommittedDurabilityUncertain { .. }
            );
            self.record_save_outcome(doc_id, resource_id, &outcome);
            // Invalidate/refresh LSP whenever source_generation actually advanced (including
            // RecoveryRequired after digest adoption), independent of committed-save count.
            if (published || after_gen != before_gen)
                && let Some(tab) = self.registry.document(doc_id)
            {
                if active_doc_id == Some(doc_id) {
                    let _ = self.editor.refresh(tab);
                    let grammar_generation = self.editor.grammar_generation();
                    let _ = self.lsp.refresh_stamp(tab.buffer(), grammar_generation);
                } else {
                    self.lsp
                        .invalidate_document_diagnostics(tab.buffer().id().raw());
                }
            }
            if published {
                saved = saved.saturating_add(1);
            }
        }
        Ok(saved)
    }
}

/// Computes the 0-based inclusive line range targeted by a line-move command.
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

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ed1cd;
#[cfg(test)]
mod w7_tests;
