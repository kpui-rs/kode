// @author kongweiguang

//! Snapshot-stable row ID generation, view-only whitespace folding, and collapsible equal runs.

use std::collections::BTreeSet;

use super::{
    DEFAULT_FOLD_CONTEXT_LINES, DiffRowId, DiffViewRow, DiffWhitespacePolicy, MIN_FOLD_RUN_LINES,
};
use crate::HunkId;
use crate::diff::{DiffRow, DiffSnapshot};

/// Contiguous equal-line slice inside `all_rows` eligible to collapse behind one fold bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FoldRange {
    pub(super) fold_id: u64,
    pub(super) start_index: usize,
    pub(super) end_index: usize,
    pub(super) line_count: u64,
    pub(super) start_left_line: u64,
    pub(super) start_right_line: u64,
    pub(super) bar_row_id: DiffRowId,
}

/// Complete row list and fold metadata built from one exact `DiffSnapshot`.
pub(super) struct BuiltViewModel {
    pub(super) all_rows: Vec<DiffViewRow>,
    pub(super) fold_entries: Vec<FoldRange>,
    pub(super) added_lines: u64,
    pub(super) removed_lines: u64,
}

/// Generates stable row IDs by mixing snapshot ID and logical ordinal (never a raw visible index).
fn stable_row_id(snapshot_id: u64, salt: u64, ordinal: u64) -> DiffRowId {
    let mixed = snapshot_id
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(salt.wrapping_mul(0xbf58_476d_1ce4_e5b9))
        .wrapping_add(ordinal.wrapping_mul(0x94d0_49bb_1331_11eb))
        .max(1);
    DiffRowId::new(mixed)
}

/// Builds the full aligned view model while never mutating the exact `DiffSnapshot`.
pub(super) fn build_view_model(
    snapshot_id: u64,
    snapshot: &DiffSnapshot,
    policy: DiffWhitespacePolicy,
) -> BuiltViewModel {
    let aligned = snapshot.aligned_rows();
    let hunk_lookup = build_hunk_lookup(snapshot);
    let mut all_rows = Vec::with_capacity(aligned.len());
    let mut added_lines = 0_u64;
    let mut removed_lines = 0_u64;
    let mut cursor_left = 1_u64;
    let mut cursor_right = 1_u64;

    for (index, raw_row) in aligned.iter().enumerate() {
        let whitespace_ignored =
            policy == DiffWhitespacePolicy::IgnoreWhitespace && is_whitespace_only_change(raw_row);
        let row = raw_row.clone();
        if !whitespace_ignored {
            match &row {
                DiffRow::Added(_) => added_lines = added_lines.saturating_add(1),
                DiffRow::Removed(_) => removed_lines = removed_lines.saturating_add(1),
                DiffRow::Modified { .. } => {
                    added_lines = added_lines.saturating_add(1);
                    removed_lines = removed_lines.saturating_add(1);
                }
                DiffRow::Equal(_) | DiffRow::Gap => {}
            }
        }
        let hunk_id = lookup_hunk_for_row(&hunk_lookup, &row);
        update_line_cursors(&row, &mut cursor_left, &mut cursor_right);
        all_rows.push(DiffViewRow::Content {
            id: stable_row_id(snapshot_id, 1, index as u64 + 1),
            row,
            hunk_id,
            from_fold: None,
            whitespace_ignored,
        });
    }

    let fold_entries = compute_fold_ranges(snapshot_id, &all_rows);
    for entry in &fold_entries {
        for slot in &mut all_rows[entry.start_index..entry.end_index] {
            if let DiffViewRow::Content { from_fold, .. } = slot {
                *from_fold = Some(entry.fold_id);
            }
        }
    }

    BuiltViewModel {
        all_rows,
        fold_entries,
        added_lines,
        removed_lines,
    }
}

/// Projects the visible row vector from `all_rows` and the current expanded fold set.
pub(super) fn project_visible_rows(
    all_rows: &[DiffViewRow],
    fold_entries: &[FoldRange],
    expanded_folds: &BTreeSet<u64>,
) -> Vec<DiffViewRow> {
    if fold_entries.is_empty() {
        return all_rows.to_vec();
    }
    let mut visible = Vec::with_capacity(all_rows.len());
    let mut fold_cursor = 0_usize;
    let mut index = 0_usize;
    while index < all_rows.len() {
        if let Some(entry) = fold_entries.get(fold_cursor)
            && index == entry.start_index
        {
            let expanded = expanded_folds.contains(&entry.fold_id);
            visible.push(DiffViewRow::UnchangedFold {
                id: entry.bar_row_id,
                fold_id: entry.fold_id,
                line_count: entry.line_count,
                expanded,
                preview_start_line: entry.start_left_line,
            });
            if expanded {
                visible.extend_from_slice(&all_rows[entry.start_index..entry.end_index]);
            }
            index = entry.end_index;
            fold_cursor += 1;
            continue;
        }
        visible.push(all_rows[index].clone());
        index += 1;
    }
    visible
}

/// Identifies contiguous unchanged runs leaving `DEFAULT_FOLD_CONTEXT_LINES` around every edit.
fn compute_fold_ranges(snapshot_id: u64, all_rows: &[DiffViewRow]) -> Vec<FoldRange> {
    let mut ranges = Vec::new();
    let mut start = 0_usize;
    let mut next_fold_id = 1_u64;
    while start < all_rows.len() {
        if !is_visually_equal(&all_rows[start]) {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < all_rows.len() && is_visually_equal(&all_rows[end]) {
            end += 1;
        }
        let lead_trim = if start == 0 {
            0
        } else {
            DEFAULT_FOLD_CONTEXT_LINES
        };
        let trail_trim = if end == all_rows.len() {
            0
        } else {
            DEFAULT_FOLD_CONTEXT_LINES
        };
        let fold_start = start.saturating_add(lead_trim);
        let fold_end = end.saturating_sub(trail_trim);
        if fold_end > fold_start && fold_end - fold_start >= MIN_FOLD_RUN_LINES {
            let start_left_line = first_line_number(&all_rows[fold_start], true).unwrap_or(1);
            let start_right_line =
                first_line_number(&all_rows[fold_start], false).unwrap_or(start_left_line);
            ranges.push(FoldRange {
                fold_id: next_fold_id,
                start_index: fold_start,
                end_index: fold_end,
                line_count: (fold_end - fold_start) as u64,
                start_left_line,
                start_right_line,
                bar_row_id: stable_row_id(snapshot_id, 2, next_fold_id),
            });
            next_fold_id += 1;
        }
        start = end;
    }
    ranges
}

fn is_visually_equal(row: &DiffViewRow) -> bool {
    matches!(
        row,
        DiffViewRow::Content {
            row: DiffRow::Equal(_),
            ..
        } | DiffViewRow::Content {
            whitespace_ignored: true,
            ..
        }
    )
}

fn is_whitespace_only_change(row: &DiffRow) -> bool {
    match row {
        DiffRow::Modified { old, new, .. } => {
            strip_ascii_whitespace(old.text()) == strip_ascii_whitespace(new.text())
        }
        DiffRow::Added(line) | DiffRow::Removed(line) => line.text().trim().is_empty(),
        DiffRow::Equal(_) | DiffRow::Gap => false,
    }
}

fn strip_ascii_whitespace(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn first_line_number(row: &DiffViewRow, left: bool) -> Option<u64> {
    let DiffViewRow::Content { row, .. } = row else {
        return None;
    };
    match (row, left) {
        (DiffRow::Equal(line), true) => Some(line.line_number()),
        (DiffRow::Equal(line), false) => Some(line.new_line_number()),
        (DiffRow::Removed(line), true) => Some(line.line_number()),
        (DiffRow::Added(line), false) => Some(line.line_number()),
        (DiffRow::Modified { old, .. }, true) => Some(old.line_number()),
        (DiffRow::Modified { new, .. }, false) => Some(new.line_number()),
        _ => None,
    }
}

fn update_line_cursors(row: &DiffRow, left: &mut u64, right: &mut u64) {
    match row {
        DiffRow::Equal(line) => {
            *left = line.line_number().saturating_add(1);
            *right = line.new_line_number().saturating_add(1);
        }
        DiffRow::Removed(line) => *left = line.line_number().saturating_add(1),
        DiffRow::Added(line) => *right = line.line_number().saturating_add(1),
        DiffRow::Modified { old, new, .. } => {
            *left = old.line_number().saturating_add(1);
            *right = new.line_number().saturating_add(1);
        }
        DiffRow::Gap => {}
    }
}

struct HunkSpan {
    id: HunkId,
    old_start: u64,
    old_end: u64,
    new_start: u64,
    new_end: u64,
}

fn build_hunk_lookup(snapshot: &DiffSnapshot) -> Vec<HunkSpan> {
    snapshot
        .hunks()
        .iter()
        .map(|hunk| {
            let header = hunk.header();
            HunkSpan {
                id: header.id(),
                old_start: header.old_start(),
                old_end: header.old_start().saturating_add(header.old_lines()),
                new_start: header.new_start(),
                new_end: header.new_start().saturating_add(header.new_lines()),
            }
        })
        .collect()
}

fn lookup_hunk_for_row(spans: &[HunkSpan], row: &DiffRow) -> Option<HunkId> {
    let (old_line, new_line) = match row {
        DiffRow::Equal(_) | DiffRow::Gap => return None,
        DiffRow::Removed(line) => (Some(line.line_number()), None),
        DiffRow::Added(line) => (None, Some(line.line_number())),
        DiffRow::Modified { old, new, .. } => (Some(old.line_number()), Some(new.line_number())),
    };
    spans
        .iter()
        .find(|span| {
            let old_match =
                old_line.is_some_and(|line| line >= span.old_start && line < span.old_end);
            let new_match =
                new_line.is_some_and(|line| line >= span.new_start && line < span.new_end);
            old_match || new_match
        })
        .map(|span| span.id)
}
