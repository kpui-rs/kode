// @author kongweiguang
#![deny(unsafe_code)]

//! Option-aware search, single-match replace, and atomic Replace All in one `UndoTree` step.

use kode_buffer::{BufferError, ByteOffset, Edit, EditTransaction, SearchDirection, UndoTree};

use super::super::KodeWorkbench;
use super::history::CursorHistoryEntry;
pub(super) use super::search_scan::collect_bounded_matches;
use super::search_scan::collect_matches_with_options;
#[cfg(test)]
pub(super) use super::search_scan::word_range_at;
use crate::workbench_app::editor::EditDelta;
use crate::workbench_app::i18n::tr;

/// Search matching flags shared by inline Find & Replace controller APIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FindOptions {
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
}

impl FindOptions {
    /// Decodes packed flag bits (`1` = case-sensitive, `2` = whole-word, `4` = regex).
    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self {
            case_sensitive: bits & 1 != 0,
            whole_word: bits & 2 != 0,
            regex: bits & 4 != 0,
        }
    }
}

impl KodeWorkbench {
    /// Searches the active buffer using packed option bits (`1` = case, `2` = word, `4` = regex).
    pub(crate) fn find_in_active_with_flags(
        &self,
        query: &str,
        option_bits: u8,
        from_offset: u64,
        direction: SearchDirection,
    ) -> Result<Option<(u64, u64, usize, usize)>, String> {
        self.find_in_active_with_options(
            query,
            FindOptions::from_bits(option_bits),
            from_offset,
            direction,
        )
    }

    /// Replaces the currently selected match using packed option bits and active revision check.
    pub(crate) fn replace_current_match_with_flags(
        &mut self,
        query: &str,
        replacement: &str,
        option_bits: u8,
        expected_revision: u64,
    ) -> Result<bool, String> {
        self.replace_current_match(
            query,
            replacement,
            FindOptions::from_bits(option_bits),
            expected_revision,
        )
    }

    /// Replaces all matches atomically in ONE `UndoTree` step using packed option bits.
    pub(crate) fn replace_all_atomic_with_flags(
        &mut self,
        query: &str,
        replacement: &str,
        option_bits: u8,
        expected_revision: u64,
    ) -> Result<usize, String> {
        self.replace_all_atomic(
            query,
            replacement,
            FindOptions::from_bits(option_bits),
            expected_revision,
        )
    }

    /// Searches the active buffer with full case/whole-word/regex support.
    pub(crate) fn find_in_active_with_options(
        &self,
        query: &str,
        options: FindOptions,
        from_offset: u64,
        direction: SearchDirection,
    ) -> Result<Option<(u64, u64, usize, usize)>, String> {
        if query.is_empty() {
            return Ok(None);
        }
        let Some(tab) = self.active_tab() else {
            return Ok(None);
        };
        let matches = collect_matches_with_options(tab.buffer(), query, options)?;
        if matches.is_empty() {
            return Ok(None);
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
        Ok(Some((start, end, active_index, total)))
    }

    /// Returns bounded matches intersecting `byte_range` using packed option flag bits.
    pub(crate) fn visible_find_matches_with_flags(
        &self,
        query: &str,
        option_bits: u8,
        byte_range: (u64, u64),
        max_matches: usize,
    ) -> Result<Vec<(u64, u64)>, String> {
        self.visible_find_matches(
            query,
            FindOptions::from_bits(option_bits),
            byte_range,
            max_matches,
        )
    }

    /// Returns bounded matches intersecting `byte_range` for highlight projection.
    pub(crate) fn visible_find_matches(
        &self,
        query: &str,
        options: FindOptions,
        byte_range: (u64, u64),
        max_matches: usize,
    ) -> Result<Vec<(u64, u64)>, String> {
        if query.is_empty() || max_matches == 0 || byte_range.0 >= byte_range.1 {
            return Ok(Vec::new());
        }
        let Some(tab) = self.active_tab() else {
            return Ok(Vec::new());
        };
        let all = collect_matches_with_options(tab.buffer(), query, options)?;
        Ok(all
            .into_iter()
            .filter(|&(s, e)| e > byte_range.0 && s < byte_range.1)
            .take(max_matches)
            .collect())
    }

    /// Returns up to `max_lines` sorted, unique 1-based line numbers containing matches (`FR-06`).
    pub(crate) fn find_match_lines_with_flags(
        &self,
        query: &str,
        option_bits: u8,
        scope: Option<(u64, u64)>,
        max_lines: usize,
    ) -> Result<Vec<u64>, String> {
        if query.is_empty() || max_lines == 0 {
            return Ok(Vec::new());
        }
        let Some(tab) = self.active_tab() else {
            return Ok(Vec::new());
        };
        let buf = tab.buffer();
        let all = collect_matches_with_options(buf, query, FindOptions::from_bits(option_bits))?;
        let mut lines = Vec::with_capacity(all.len().min(max_lines));
        for (start, end) in all {
            if let Some((lo, hi)) = scope
                && (start < lo || end > hi)
            {
                continue;
            }
            if let Ok(pos) = buf.offset_to_line_col(ByteOffset(start)) {
                let one_based = pos.line.saturating_add(1);
                if lines.last().copied() != Some(one_based) {
                    lines.push(one_based);
                    if lines.len() >= max_lines {
                        break;
                    }
                }
            }
        }
        Ok(lines)
    }

    /// Replaces the currently selected match if it matches `query` at `expected_revision`.
    pub(crate) fn replace_current_match(
        &mut self,
        query: &str,
        replacement: &str,
        options: FindOptions,
        expected_revision: u64,
    ) -> Result<bool, String> {
        if query.is_empty() {
            return Ok(false);
        }
        let (sel_start, sel_end) = {
            let Some((_, rev)) = self.active_document_identity() else {
                return Ok(false);
            };
            if rev != expected_revision {
                return Err(tr("search-doc-changed"));
            }
            let Some((s, e)) = self.active_view_state().selection_range() else {
                return Ok(false);
            };
            (s, e)
        };
        let is_exact_match = {
            let Some(tab) = self.active_tab() else {
                return Ok(false);
            };
            let matches = collect_matches_with_options(tab.buffer(), query, options)?;
            matches.contains(&(sel_start, sel_end))
        };
        if !is_exact_match {
            return Ok(false);
        }
        self.apply_tracked_edit_with_cursor(
            ByteOffset(sel_start),
            ByteOffset(sel_end),
            replacement,
            true,
            Some(sel_start.saturating_add(replacement.len() as u64)),
        )?;
        Ok(true)
    }

    /// Replaces all matches atomically in a SINGLE `UndoTree` step after validating `expected_revision`.
    pub(crate) fn replace_all_atomic(
        &mut self,
        query: &str,
        replacement: &str,
        options: FindOptions,
        expected_revision: u64,
    ) -> Result<usize, String> {
        if query.is_empty() {
            return Ok(0);
        }
        let document_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "there is no active document".to_string())?;
        let current_rev = self
            .active_tab()
            .ok_or_else(|| "active document state is unavailable".to_string())?
            .buffer()
            .revision()
            .raw();
        if current_rev != expected_revision {
            return Err(tr("search-err-replace-all-cancelled"));
        }
        let matches = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            collect_matches_with_options(tab.buffer(), query, options)?
        };
        if matches.is_empty() {
            return Ok(0);
        }
        let count = matches.len();
        let first_start = matches[0].0;
        let last_end = matches[count - 1].1;
        let edits: Vec<Edit> = matches
            .iter()
            .map(|&(s, e)| Edit::new(ByteOffset(s), ByteOffset(e), replacement))
            .collect();
        self.apply_multi_edit_atomic(document_id, edits, first_start, last_end)?;
        Ok(count)
    }

    /// Commits a validated non-overlapping edit batch as one lockstep `UndoTree` transition.
    #[allow(
        clippy::too_many_lines,
        reason = "Atomic multi-edit keeps delta composition, undo recording, and projections in one transaction"
    )]
    pub(crate) fn apply_multi_edit_atomic(
        &mut self,
        document_id: kode_core::services::DocumentId,
        edits: Vec<Edit>,
        first_start: u64,
        last_end: u64,
    ) -> Result<(), String> {
        let before_offset = self.active_view_state().offset;
        let before_views = self.capture_views_for_document(document_id);
        let (next_offset, file_backed, prev_depth, reset_history, old_len, new_len, deltas) = {
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            let buffer = tab.buffer_mut();
            let old_len = buffer.len();
            let old_total_lines = buffer.line_count();
            // Buffer applies edits in descending byte order; build matching sequential deltas
            // so folding/outline are shifted once in the same coordinate order.
            let mut ordered = edits.clone();
            ordered.sort_by_key(|right| std::cmp::Reverse(right.start().0));
            let mut running_total = old_total_lines;
            let mut deltas = Vec::with_capacity(ordered.len());
            for edit in &ordered {
                let old_start_line = buffer
                    .offset_to_line_col(edit.start())
                    .map_or(0, |position| position.line);
                let old_end_line = buffer
                    .offset_to_line_col(edit.end())
                    .map_or(0, |position| position.line)
                    .saturating_add(1);
                let inserted_lines =
                    (edit.replacement().matches('\n').count() as u64).saturating_add(1);
                let removed = old_end_line.saturating_sub(old_start_line);
                running_total = running_total
                    .saturating_add(inserted_lines)
                    .saturating_sub(removed);
                deltas.push(EditDelta::from_parts(
                    old_start_line,
                    old_end_line,
                    inserted_lines,
                    running_total,
                    edit.start().0,
                    edit.end().0,
                    edit.start()
                        .0
                        .saturating_add(edit.replacement().len() as u64),
                ));
            }
            let entry = self.undo_history.entry(document_id).or_default();
            entry.tree.break_coalescing();
            let prev_depth = entry.tree.undo_depth();
            let tx = EditTransaction::new(buffer.revision(), edits.clone(), None, None);
            let mut reset_history = false;
            match entry.tree.apply(buffer, tx) {
                Ok(()) => {}
                Err(BufferError::StaleHistory) => {
                    let mut fresh = UndoTree::new();
                    let retry_tx = EditTransaction::new(buffer.revision(), edits, None, None);
                    fresh
                        .apply(buffer, retry_tx)
                        .map_err(|error| format!("replace-all failed: {error}"))?;
                    entry.tree = fresh;
                    reset_history = true;
                }
                Err(error) => return Err(format!("replace-all failed: {error}")),
            }
            let new_len = buffer.len();
            if let Some(last) = deltas.last_mut() {
                last.new_total_lines = buffer.line_count();
            }
            self.editor.apply_edit_deltas(&deltas);
            for edit in &ordered {
                self.lsp.record_incremental_edit(
                    buffer.id().raw(),
                    edit.start().0,
                    edit.end().0,
                    edit.replacement(),
                );
            }
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.advance_stamp(buffer, grammar_generation)?;
            let next_offset = first_start.min(new_len);
            let file_backed = buffer.metadata().path().is_some();
            (
                next_offset,
                file_backed,
                prev_depth,
                reset_history,
                old_len,
                new_len,
                deltas,
            )
        };
        let suffix_after_last = old_len.saturating_sub(last_end);
        let mapped_new_end = new_len.saturating_sub(suffix_after_last);
        self.clear_active_selection();
        self.clamp_views_for_document(document_id);
        self.set_active_cursor_offset(next_offset);
        let after_views = self.capture_views_for_document(document_id);
        if let Some(entry) = self.undo_history.get_mut(&document_id) {
            entry.record_transition(
                prev_depth,
                reset_history,
                CursorHistoryEntry {
                    before_cursor: before_offset,
                    after_cursor: next_offset,
                    edit_start: first_start,
                    edit_old_end: last_end,
                    edit_new_end: mapped_new_end,
                    deltas,
                    before_views,
                    after_views,
                },
            );
        }
        self.request_analysis(document_id);
        if file_backed {
            self.git_refresh_dirty = true;
        }
        Ok(())
    }
}
