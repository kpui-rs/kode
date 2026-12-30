// @author kongweiguang
#![deny(unsafe_code)]

//! Tuple-returning cross-module multi-cursor helpers and UTF-8 line/char stepping utilities.

use kode_editor::multicursor::{MultiCursorCommand, MultiCursorEditOptions, SelectionSet};

use super::super::KodeWorkbench;
use super::MultiCursorProjection;

/// Compact tuple projection `(count, extra_carets, extra_selections)` exported across modules.
pub(crate) type ProjectionTuple = (usize, Vec<u64>, Vec<(u64, u64)>);

impl KodeWorkbench {
    /// Tuple-returning multi-cursor edit helper keeping `controller::editor_ops` private.
    pub(crate) fn apply_multicursor_command_tuple(
        &mut self,
        command: &MultiCursorCommand,
        options: &MultiCursorEditOptions,
        non_coalescing: bool,
    ) -> Result<ProjectionTuple, String> {
        self.apply_multicursor_command(command, options, non_coalescing)
            .map(MultiCursorProjection::into_tuple)
    }

    /// Tuple-returning `Ctrl+D` / `Alt+J` helper.
    pub(crate) fn add_next_occurrence_mc_tuple(
        &mut self,
    ) -> Result<(bool, ProjectionTuple), String> {
        self.add_next_occurrence_mc()
            .map(|(added, proj)| (added, proj.into_tuple()))
    }

    /// Tuple-returning `Ctrl+Shift+L` helper.
    pub(crate) fn select_all_occurrences_mc_tuple(
        &mut self,
    ) -> Result<(usize, ProjectionTuple), String> {
        self.select_all_occurrences_mc()
            .map(|(count, proj)| (count, proj.into_tuple()))
    }

    /// Selects all matches of a Find query as multi-cursors (capped at `MAX_MULTI_CURSORS`).
    ///
    /// Returns `(selected_count, capped, projection_tuple)` without disturbing existing cursors
    /// when the query yields zero matches.
    pub(crate) fn select_all_find_matches_mc_tuple(
        &mut self,
        query: &str,
        option_bits: u8,
        scope: Option<(u64, u64)>,
    ) -> Result<(usize, bool, ProjectionTuple), String> {
        if query.is_empty() {
            return Ok((0, false, self.active_multicursor_projection().into_tuple()));
        }
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "no active document".to_string())?;
        let view_id = self
            .registry
            .active_view()
            .ok_or_else(|| "no active view".to_string())?;
        let options = super::super::search::FindOptions::from_bits(option_bits);
        let (rev, doc_len, raw_matches) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document".to_string())?;
            let buf = tab.buffer();
            let raw = super::super::search_scan::collect_matches_with_options(buf, query, options)?;
            (buf.revision().raw(), buf.len(), raw)
        };
        let filtered: Vec<(u64, u64)> = raw_matches
            .into_iter()
            .filter(|&(s, e)| scope.is_none_or(|(lo, hi)| s >= lo && e <= hi))
            .collect();
        if filtered.is_empty() {
            return Ok((0, false, self.active_multicursor_projection().into_tuple()));
        }
        let cap = kode_editor::MAX_MULTI_CURSORS;
        let capped = filtered.len() > cap;
        let max_len = usize::try_from(doc_len).unwrap_or(usize::MAX);
        let ranges: Vec<(usize, usize)> = filtered
            .into_iter()
            .take(cap)
            .filter_map(|(s, e)| {
                let start = usize::try_from(s).ok()?.min(max_len);
                let end = usize::try_from(e).ok()?.min(max_len);
                (start < end).then_some((start, end))
            })
            .collect();
        if ranges.is_empty() {
            return Ok((0, false, self.active_multicursor_projection().into_tuple()));
        }
        let first_range = ranges[0];
        let count = ranges.len();
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        slot.memory.record(slot.set.snapshot(), rev);
        slot.set = SelectionSet::from_ranges(ranges, 0);
        slot.whole_word = options.whole_word;
        let proj = self.sync_active_primary_from_mc(doc_id, view_id);
        self.select_byte_range_centered_if_offscreen(first_range.0 as u64, first_range.1 as u64);
        Ok((count, capped, proj.into_tuple()))
    }

    /// Tuple-returning `Ctrl+Alt+Up/Down` helper.
    pub(crate) fn add_cursor_vertically_mc_tuple(
        &mut self,
        down: bool,
        tab_width: usize,
    ) -> Result<(bool, ProjectionTuple), String> {
        self.add_cursor_vertically_mc(down, tab_width)
            .map(|(added, proj)| (added, proj.into_tuple()))
    }

    /// Tuple-returning `Shift+Alt+I` helper.
    pub(crate) fn add_cursors_to_line_ends_mc_tuple(
        &mut self,
    ) -> Result<(usize, ProjectionTuple), String> {
        self.add_cursors_to_line_ends_mc()
            .map(|(count, proj)| (count, proj.into_tuple()))
    }

    /// Tuple-returning `Ctrl+U` cursor undo helper.
    pub(crate) fn undo_cursor_mc_tuple(&mut self) -> Option<ProjectionTuple> {
        self.undo_cursor_mc().map(MultiCursorProjection::into_tuple)
    }

    /// Tuple-returning multi-cursor navigation helper.
    pub(crate) fn move_multicursor_all_tuple(
        &mut self,
        delta_line: i64,
        delta_col: i64,
        edge_to_end: Option<bool>,
        extend: bool,
    ) -> Result<ProjectionTuple, String> {
        self.move_multicursor_all(delta_line, delta_col, edge_to_end, extend)
            .map(MultiCursorProjection::into_tuple)
    }

    /// Moves all active cursors horizontally, vertically, or to Smart Home / line end.
    pub(crate) fn move_multicursor_all(
        &mut self,
        delta_line: i64,
        delta_col: i64,
        edge_to_end: Option<bool>,
        extend: bool,
    ) -> Result<MultiCursorProjection, String> {
        let (doc_id, view_id, rev, text) = self.active_mc_doc_context()?;
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        slot.memory.record(slot.set.snapshot(), rev);
        let mut ranges = Vec::with_capacity(slot.set.len());
        let primary_idx = slot.set.primary_idx();
        for sel in slot.set.selections() {
            let new_head = if let Some(to_end) = edge_to_end {
                let (ls, le) = line_bounds_at_byte(&text, sel.head);
                if to_end {
                    le
                } else {
                    ls + super::super::super::cursor::smart_home_rel_byte(
                        &text[ls..le],
                        sel.head.saturating_sub(ls),
                    )
                }
            } else if delta_col != 0 {
                step_char_boundary(&text, sel.head, delta_col)
            } else {
                step_line_boundary(&text, sel.head, delta_line)
            };
            let new_anchor = if extend { sel.anchor } else { new_head };
            ranges.push((new_anchor, new_head));
        }
        slot.set = SelectionSet::from_ranges(ranges, primary_idx);
        Ok(self.sync_active_primary_from_mc(doc_id, view_id))
    }
}

/// Resolves `ToggleLineComment` to explicit delimiters when the file extension is outside
/// `kode_editor::Language` (such as Haskell `.hs`/`.lhs`).
pub(super) fn resolve_comment_command(
    command: &MultiCursorCommand,
    options: &MultiCursorEditOptions,
    display_path: Option<&str>,
) -> Option<MultiCursorCommand> {
    if !matches!(command, MultiCursorCommand::ToggleLineComment) || options.language.is_some() {
        return None;
    }
    let path = display_path?;
    let (prefix, suffix) = kode_editor::editing_helpers::comment_prefix_for_path(path)?;
    Some(MultiCursorCommand::ToggleLineCommentWith { prefix, suffix })
}

/// Detects whether the leading indented lines in a document sample predominantly use hard tabs.
pub(crate) fn detect_buffer_uses_tabs(sample: &str) -> bool {
    let mut tabs = 0_usize;
    let mut spaces = 0_usize;
    for line in sample.lines() {
        if line.starts_with('\t') {
            tabs += 1;
        } else if line.starts_with("  ") {
            spaces += 1;
        }
    }
    tabs > spaces
}

fn line_bounds_at_byte(text: &str, offset: usize) -> (usize, usize) {
    let clamped = offset.min(text.len());
    let ls = text[..clamped].rfind('\n').map_or(0, |idx| idx + 1);
    let raw_le = text[clamped..]
        .find('\n')
        .map_or(text.len(), |idx| clamped + idx);
    let le = if raw_le > ls && text.as_bytes()[raw_le - 1] == b'\r' {
        raw_le - 1
    } else {
        raw_le
    };
    (ls, le)
}

fn step_char_boundary(text: &str, offset: usize, delta: i64) -> usize {
    let mut pos = offset.min(text.len());
    if delta < 0 {
        for _ in 0..delta.unsigned_abs() {
            if let Some((idx, _)) = text[..pos].char_indices().next_back() {
                pos = idx;
            } else {
                break;
            }
        }
    } else {
        for _ in 0..delta as u64 {
            if let Some(ch) = text[pos..].chars().next() {
                pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }
    pos
}

fn step_line_boundary(text: &str, offset: usize, delta: i64) -> usize {
    let (ls, le) = line_bounds_at_byte(text, offset);
    let col = text[ls..offset.min(le)].chars().count();
    let mut line_starts = vec![0_usize];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    let cur_line = line_starts.partition_point(|&s| s <= ls).saturating_sub(1);
    let target_line = if delta < 0 {
        cur_line.saturating_sub(delta.unsigned_abs() as usize)
    } else {
        cur_line
            .saturating_add(delta as usize)
            .min(line_starts.len().saturating_sub(1))
    };
    let dst_ls = line_starts[target_line];
    let (_, dst_le) = line_bounds_at_byte(text, dst_ls);
    let dst_slice = &text[dst_ls..dst_le];
    let byte = dst_slice
        .char_indices()
        .nth(col)
        .map_or(dst_slice.len(), |(idx, _)| idx);
    dst_ls + byte
}
