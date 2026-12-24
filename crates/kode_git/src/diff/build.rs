// @author kongweiguang

//! Bounded-context hunk grouping and changed-row pairing.

use super::algorithm::{DiffOp, intraline_changes};
use super::model::{DiffHunk, DiffLine, DiffRow};
use crate::{DiffHunkHeader, HunkId};

const CONTEXT_LINES: usize = 3;
type IndexedDiffLine<'a> = (usize, &'a str);
type ChangeRun<'a> = (Vec<IndexedDiffLine<'a>>, Vec<IndexedDiffLine<'a>>, usize);

/// Groups nearby edits with three lines of context and assigns unique snapshot hunk IDs.
pub(super) fn build_hunks(ops: &[DiffOp], old: &[&str], new: &[&str]) -> Vec<DiffHunk> {
    let ranges = hunk_ranges(ops);
    let (old_before, new_before) = prefix_positions(ops);
    ranges
        .into_iter()
        .enumerate()
        .map(|(hunk_index, range)| {
            let mut rows = Vec::new();
            let mut old_count = 0_u64;
            let mut new_count = 0_u64;
            append_rows(
                ops,
                range.clone(),
                old,
                new,
                &mut rows,
                &mut old_count,
                &mut new_count,
            );
            let old_start = if old_count == 0 {
                old_before[range.start]
            } else {
                old_before[range.start].saturating_add(1)
            };
            let new_start = if new_count == 0 {
                new_before[range.start]
            } else {
                new_before[range.start].saturating_add(1)
            };
            DiffHunk {
                header: DiffHunkHeader::new(old_start, old_count, new_start, new_count)
                    .with_id(HunkId::new(hunk_index as u64 + 1)),
                rows,
            }
        })
        .collect()
}

/// Builds the complete aligned row stream while pairing adjacent replacements.
pub(super) fn build_aligned_rows(ops: &[DiffOp], old: &[&str], new: &[&str]) -> Vec<DiffRow> {
    let mut rows = Vec::with_capacity(ops.len());
    let mut cursor = 0_usize;
    while cursor < ops.len() {
        match ops[cursor] {
            DiffOp::Equal {
                old: old_index,
                new: new_index,
            } => {
                if let Some(line) = old.get(old_index) {
                    rows.push(DiffRow::Equal(DiffLine::with_paired_line(
                        old_index as u64 + 1,
                        new_index as u64 + 1,
                        line,
                    )));
                }
                cursor += 1;
            }
            _ => {
                let (removed, added, next) = collect_change_run(ops, cursor, ops.len(), old, new);
                pair_change_run(removed, added, &mut rows);
                cursor = next;
            }
        }
    }
    rows
}

/// Expands each changed operation by context and merges overlapping windows.
fn hunk_ranges(ops: &[DiffOp]) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::<std::ops::Range<usize>>::new();
    for (index, operation) in ops.iter().enumerate() {
        if matches!(operation, DiffOp::Equal { .. }) {
            continue;
        }
        let start = index.saturating_sub(CONTEXT_LINES);
        let end = index.saturating_add(CONTEXT_LINES + 1).min(ops.len());
        if let Some(last) = ranges.last_mut()
            && start <= last.end
        {
            last.end = last.end.max(end);
        } else {
            ranges.push(start..end);
        }
    }
    ranges
}

/// Records consumed old and new line counts before every edit operation.
fn prefix_positions(ops: &[DiffOp]) -> (Vec<u64>, Vec<u64>) {
    let mut old_positions = Vec::with_capacity(ops.len() + 1);
    let mut new_positions = Vec::with_capacity(ops.len() + 1);
    let (mut old_count, mut new_count) = (0_u64, 0_u64);
    for operation in ops {
        old_positions.push(old_count);
        new_positions.push(new_count);
        match operation {
            DiffOp::Equal { .. } => {
                old_count = old_count.saturating_add(1);
                new_count = new_count.saturating_add(1);
            }
            DiffOp::Delete { .. } => old_count = old_count.saturating_add(1),
            DiffOp::Insert { .. } => new_count = new_count.saturating_add(1),
        }
    }
    old_positions.push(old_count);
    new_positions.push(new_count);
    (old_positions, new_positions)
}

/// Converts one hunk operation window to paired line rows and exact side counts.
fn append_rows(
    ops: &[DiffOp],
    range: std::ops::Range<usize>,
    old: &[&str],
    new: &[&str],
    rows: &mut Vec<DiffRow>,
    old_count: &mut u64,
    new_count: &mut u64,
) {
    let mut cursor = range.start;
    while cursor < range.end {
        match ops[cursor] {
            DiffOp::Equal {
                old: old_index,
                new: new_index,
            } => {
                if let (Some(old_line), Some(_new_line)) = (old.get(old_index), new.get(new_index))
                {
                    rows.push(DiffRow::Equal(DiffLine::with_paired_line(
                        old_index as u64 + 1,
                        new_index as u64 + 1,
                        old_line,
                    )));
                }
                *old_count = old_count.saturating_add(1);
                *new_count = new_count.saturating_add(1);
                cursor += 1;
            }
            _ => {
                let (removed, added, next) = collect_change_run(ops, cursor, range.end, old, new);
                pair_change_run(removed, added, rows);
                *old_count = old_count.saturating_add(removed_count(ops, cursor, next));
                *new_count = new_count.saturating_add(added_count(ops, cursor, next));
                cursor = next;
            }
        }
    }
}

/// Collects contiguous removed and added line references in source order.
fn collect_change_run<'a>(
    ops: &[DiffOp],
    start: usize,
    end: usize,
    old: &'a [&'a str],
    new: &'a [&'a str],
) -> ChangeRun<'a> {
    let mut removed = Vec::new();
    let mut added = Vec::new();
    let mut cursor = start;
    while cursor < end {
        match ops[cursor] {
            DiffOp::Delete { old: index } => {
                if let Some(line) = old.get(index) {
                    removed.push((index, *line));
                }
            }
            DiffOp::Insert { new: index } => {
                if let Some(line) = new.get(index) {
                    added.push((index, *line));
                }
            }
            DiffOp::Equal { .. } => break,
        }
        cursor += 1;
    }
    (removed, added, cursor)
}

/// Pairs replacement lines and leaves excess additions or removals as one-sided rows.
fn pair_change_run(
    removed: Vec<(usize, &str)>,
    added: Vec<(usize, &str)>,
    rows: &mut Vec<DiffRow>,
) {
    let paired = removed.len().min(added.len());
    for index in 0..paired {
        if let (Some((old_index, old_line)), Some((new_index, new_line))) =
            (removed.get(index), added.get(index))
        {
            let old_display = DiffLine::new(*old_index as u64 + 1, old_line);
            let new_display = DiffLine::new(*new_index as u64 + 1, new_line);
            let changes = intraline_changes(old_display.text(), new_display.text());
            rows.push(DiffRow::Modified {
                old: old_display,
                new: new_display,
                changes,
            });
        }
    }
    for (index, line) in removed.iter().skip(paired) {
        rows.push(DiffRow::Removed(DiffLine::new(*index as u64 + 1, line)));
    }
    for (index, line) in added.iter().skip(paired) {
        rows.push(DiffRow::Added(DiffLine::new(*index as u64 + 1, line)));
    }
}

/// Counts removed operations in one contiguous change run.
fn removed_count(ops: &[DiffOp], start: usize, end: usize) -> u64 {
    ops[start..end]
        .iter()
        .filter(|operation| matches!(operation, DiffOp::Delete { .. }))
        .count() as u64
}

/// Counts added operations in one contiguous change run.
fn added_count(ops: &[DiffOp], start: usize, end: usize) -> u64 {
    ops[start..end]
        .iter()
        .filter(|operation| matches!(operation, DiffOp::Insert { .. }))
        .count() as u64
}
