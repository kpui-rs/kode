// @author kongweiguang
#![deny(unsafe_code)]

//! Validation and `TsInputEdit` planning for single- and multi-delta incremental reparses.
//!
//! Coalesced typing bursts deliver a chronological slice of `EditDelta`s describing edits from
//! `old_source` to `new_source`. Every delta is validated strictly against running byte lengths,
//! `u32` Tree-sitter bounds, line counts, and untouched prefix/suffix equality before emitting
//! edits; any inconsistency returns `None` so callers fall back cleanly to a full reparse.

use kode_editor::{TsInputEdit, TsPoint};

use crate::workbench_app::editor::EditDelta;

/// Validated incremental edit plan ready to apply sequentially to a retained `TsDocument`.
pub(super) enum IncrementalPlan {
    /// Exact chronological per-delta edits (preserves disjoint multi-cursor locality).
    Sequential(Vec<TsInputEdit>),
    /// Single exact envelope edit used when an interior delta inserts newlines and later deltas
    /// may overwrite inside the inserted span, hiding intermediate newline columns.
    Envelope(TsInputEdit),
}

struct ValidatedBounds {
    untouched_prefix: usize,
    old_end: usize,
    new_end: usize,
    edits: Vec<EditCoords>,
}

#[derive(Clone, Copy)]
struct EditCoords {
    start: usize,
    old_end: usize,
    new_end: usize,
    old_start_line: u64,
    old_end_line: u64,
    inserted_lines: u64,
}

/// Validates `deltas` chronologically and computes exact Tree-sitter edits.
///
/// Returns `None` whenever the delta list is empty, truncated, out of bounds, overflows `u32`,
/// disagrees with line counts, or diverges from the untouched prefix/suffix of `new_source`.
pub(super) fn plan_incremental_edits(
    old_source: &str,
    new_source: &str,
    deltas: &[EditDelta],
) -> Option<IncrementalPlan> {
    if deltas.is_empty() {
        return None;
    }
    let _ = u32::try_from(old_source.len()).ok()?;
    let _ = u32::try_from(new_source.len()).ok()?;

    let mut line_index = LineOffsetIndex::new(old_source);
    let initial_lines = line_index.line_count() as u64;
    let new_lines = count_lines(new_source.as_bytes());
    let validated = validate_sequence(old_source, new_source, initial_lines, new_lines, deltas)?;

    match build_sequential_edits(new_source, &mut line_index, &validated.edits) {
        SequentialOutcome::Edits(sequential) => Some(IncrementalPlan::Sequential(sequential)),
        SequentialOutcome::NeedsEnvelope => {
            // Interior multiline deltas lack intermediate column offsets; use the exact
            // validated prefix/suffix envelope only when every preceding invariant passed.
            build_envelope_edit(old_source, new_source, &validated).map(IncrementalPlan::Envelope)
        }
        SequentialOutcome::Invalid => None,
    }
}

enum SequentialOutcome {
    Edits(Vec<TsInputEdit>),
    NeedsEnvelope,
    Invalid,
}

fn validate_sequence(
    old_source: &str,
    new_source: &str,
    initial_lines: u64,
    final_lines: u64,
    deltas: &[EditDelta],
) -> Option<ValidatedBounds> {
    let mut cur_len = old_source.len();
    let mut cur_lines = initial_lines;
    let mut untouched_prefix = cur_len;
    let mut untouched_suffix = cur_len;
    let mut edits = Vec::with_capacity(deltas.len());

    for delta in deltas {
        let start = usize::try_from(delta.old_start_byte).ok()?;
        let old_end = usize::try_from(delta.old_end_byte).ok()?;
        let new_end = usize::try_from(delta.new_end_byte).ok()?;
        if start > old_end || old_end > cur_len || new_end < start {
            return None;
        }
        let removed = old_end.checked_sub(start)?;
        let inserted = new_end.checked_sub(start)?;
        let next_len = cur_len.checked_sub(removed)?.checked_add(inserted)?;
        let _ = u32::try_from(next_len).ok()?;

        if delta.inserted_lines == 0
            || delta.old_end_line <= delta.old_start_line
            || delta.old_end_line > cur_lines
        {
            return None;
        }
        let removed_lines = delta.old_end_line.checked_sub(delta.old_start_line)?;
        let next_lines = cur_lines
            .checked_sub(removed_lines)?
            .checked_add(delta.inserted_lines)?;
        if delta.new_total_lines != next_lines {
            return None;
        }

        untouched_prefix = untouched_prefix.min(start);
        let suffix_after = cur_len.checked_sub(old_end)?;
        untouched_suffix = untouched_suffix.min(suffix_after);

        edits.push(EditCoords {
            start,
            old_end,
            new_end,
            old_start_line: delta.old_start_line,
            old_end_line: delta.old_end_line,
            inserted_lines: delta.inserted_lines,
        });
        cur_len = next_len;
        cur_lines = next_lines;
    }

    if cur_len != new_source.len() || cur_lines != final_lines {
        return None;
    }
    let max_untouched = old_source.len().min(new_source.len());
    if untouched_prefix.saturating_add(untouched_suffix) > max_untouched {
        untouched_suffix = max_untouched.saturating_sub(untouched_prefix);
    }
    let old_end = old_source.len().checked_sub(untouched_suffix)?;
    let new_end = new_source.len().checked_sub(untouched_suffix)?;
    if !old_source.is_char_boundary(untouched_prefix)
        || !old_source.is_char_boundary(old_end)
        || !new_source.is_char_boundary(untouched_prefix)
        || !new_source.is_char_boundary(new_end)
    {
        return None;
    }
    if old_source.as_bytes()[..untouched_prefix] != new_source.as_bytes()[..untouched_prefix]
        || old_source.as_bytes()[old_end..] != new_source.as_bytes()[new_end..]
    {
        return None;
    }

    Some(ValidatedBounds {
        untouched_prefix,
        old_end,
        new_end,
        edits,
    })
}

fn build_sequential_edits(
    new_source: &str,
    line_index: &mut LineOffsetIndex,
    coords: &[EditCoords],
) -> SequentialOutcome {
    let mut out = Vec::with_capacity(coords.len());
    let last_index = coords.len().saturating_sub(1);
    for (index, edit) in coords.iter().enumerate() {
        let (Some(start_point), Some(old_end_point)) = (
            line_index.point_of(edit.start),
            line_index.point_of(edit.old_end),
        ) else {
            return SequentialOutcome::Invalid;
        };
        if edit.old_start_line != u64::from(start_point.row)
            || edit.old_end_line != u64::from(old_end_point.row).saturating_add(1)
        {
            return SequentialOutcome::Invalid;
        }
        let new_end_point = match compute_new_end_point(
            new_source,
            start_point,
            edit,
            index == last_index,
        ) {
            NewEndOutcome::Point(point) => point,
            NewEndOutcome::NeedsEnvelope => return SequentialOutcome::NeedsEnvelope,
            NewEndOutcome::Invalid => return SequentialOutcome::Invalid,
        };

        let is_noop = edit.start == edit.old_end && edit.old_end == edit.new_end;
        if !is_noop {
            let (Ok(start_byte), Ok(old_end_byte), Ok(new_end_byte)) = (
                u32::try_from(edit.start),
                u32::try_from(edit.old_end),
                u32::try_from(edit.new_end),
            ) else {
                return SequentialOutcome::Invalid;
            };
            out.push(TsInputEdit {
                start_byte,
                old_end_byte,
                new_end_byte,
                start_point,
                old_end_point,
                new_end_point,
            });
        }

        if index < last_index {
            let byte_delta = (edit.new_end as i128) - (edit.old_end as i128);
            if line_index
                .apply_single_line_replacement(
                    start_point.row as usize,
                    old_end_point.row as usize,
                    byte_delta,
                )
                .is_none()
            {
                return SequentialOutcome::Invalid;
            }
        }
    }
    SequentialOutcome::Edits(out)
}

enum NewEndOutcome {
    Point(TsPoint),
    NeedsEnvelope,
    Invalid,
}

fn compute_new_end_point(
    new_source: &str,
    start_point: TsPoint,
    edit: &EditCoords,
    is_last: bool,
) -> NewEndOutcome {
    let Some(inserted_bytes) = edit.new_end.checked_sub(edit.start) else {
        return NewEndOutcome::Invalid;
    };
    if edit.inserted_lines == 1 {
        let Ok(inserted_u32) = u32::try_from(inserted_bytes) else {
            return NewEndOutcome::Invalid;
        };
        let Some(column) = start_point.column.checked_add(inserted_u32) else {
            return NewEndOutcome::Invalid;
        };
        return NewEndOutcome::Point(TsPoint {
            row: start_point.row,
            column,
        });
    }
    if !is_last {
        // Intermediate multiline edit: switch to the exact envelope edit.
        return NewEndOutcome::NeedsEnvelope;
    }
    if !new_source.is_char_boundary(edit.start) || !new_source.is_char_boundary(edit.new_end) {
        return NewEndOutcome::Invalid;
    }
    let Some(slice) = new_source.as_bytes().get(edit.start..edit.new_end) else {
        return NewEndOutcome::Invalid;
    };
    let newlines = slice.iter().filter(|&&b| b == b'\n').count() as u64;
    if newlines.saturating_add(1) != edit.inserted_lines {
        return NewEndOutcome::Invalid;
    }
    match advance_point(start_point, slice) {
        Some(point) => NewEndOutcome::Point(point),
        None => NewEndOutcome::Invalid,
    }
}

fn build_envelope_edit(
    old_source: &str,
    new_source: &str,
    validated: &ValidatedBounds,
) -> Option<TsInputEdit> {
    let prefix = validated.untouched_prefix;
    let start_point = advance_point(TsPoint { row: 0, column: 0 }, &old_source.as_bytes()[..prefix])?;
    let old_end_point = advance_point(
        start_point,
        &old_source.as_bytes()[prefix..validated.old_end],
    )?;
    let new_end_point = advance_point(
        start_point,
        &new_source.as_bytes()[prefix..validated.new_end],
    )?;
    Some(TsInputEdit {
        start_byte: u32::try_from(prefix).ok()?,
        old_end_byte: u32::try_from(validated.old_end).ok()?,
        new_end_byte: u32::try_from(validated.new_end).ok()?,
        start_point,
        old_end_point,
        new_end_point,
    })
}

/// Line-start table with a lazy tail shift so repeated edits on the same line run in O(log N)
/// instead of shifting every trailing line offset on every keystroke.
struct LineOffsetIndex {
    starts: Vec<usize>,
    tail_from: usize,
    tail_shift: i128,
}

impl LineOffsetIndex {
    fn new(source: &str) -> Self {
        let mut starts = vec![0_usize];
        for (index, byte) in source.as_bytes().iter().enumerate() {
            if *byte == b'\n' {
                starts.push(index.saturating_add(1));
            }
        }
        let tail_from = starts.len();
        Self {
            starts,
            tail_from,
            tail_shift: 0,
        }
    }

    fn line_count(&self) -> usize {
        self.starts.len()
    }

    fn start_at(&self, index: usize) -> Option<usize> {
        let base = *self.starts.get(index)?;
        if index >= self.tail_from {
            shift_usize(base, self.tail_shift)
        } else {
            Some(base)
        }
    }

    fn point_of(&self, byte: usize) -> Option<TsPoint> {
        let mut low = 0_usize;
        let mut high = self.starts.len();
        while low < high {
            let mid = low + (high - low) / 2;
            if self.start_at(mid)? <= byte {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let row = low.checked_sub(1)?;
        let line_start = self.start_at(row)?;
        let column = byte.checked_sub(line_start)?;
        Some(TsPoint {
            row: u32::try_from(row).ok()?,
            column: u32::try_from(column).ok()?,
        })
    }

    fn apply_single_line_replacement(
        &mut self,
        start_row: usize,
        old_end_row: usize,
        byte_delta: i128,
    ) -> Option<()> {
        let tail_index = old_end_row.checked_add(1)?;
        if start_row == old_end_row {
            if byte_delta == 0 || tail_index >= self.starts.len() {
                return Some(());
            }
            if tail_index == self.tail_from {
                self.tail_shift = self.tail_shift.checked_add(byte_delta)?;
                return Some(());
            }
            self.flush_tail()?;
            self.tail_from = tail_index;
            self.tail_shift = byte_delta;
            return Some(());
        }
        self.flush_tail()?;
        let remove_start = start_row.checked_add(1)?;
        if remove_start <= old_end_row {
            self.starts.drain(remove_start..=old_end_row);
        }
        self.tail_from = remove_start.min(self.starts.len());
        self.tail_shift = byte_delta;
        Some(())
    }

    fn flush_tail(&mut self) -> Option<()> {
        if self.tail_shift != 0 {
            for slot in &mut self.starts[self.tail_from..] {
                *slot = shift_usize(*slot, self.tail_shift)?;
            }
            self.tail_shift = 0;
        }
        self.tail_from = self.starts.len();
        Some(())
    }
}

fn shift_usize(value: usize, delta: i128) -> Option<usize> {
    let shifted = (value as i128).checked_add(delta)?;
    usize::try_from(shifted).ok()
}

fn count_lines(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        .saturating_add(1) as u64
}

fn advance_point(mut point: TsPoint, bytes: &[u8]) -> Option<TsPoint> {
    let mut last_newline = None;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' {
            point.row = point.row.checked_add(1)?;
            last_newline = Some(index);
        }
    }
    point.column = match last_newline {
        Some(pos) => u32::try_from(bytes.len().saturating_sub(pos.saturating_add(1))).ok()?,
        None => point.column.checked_add(u32::try_from(bytes.len()).ok()?)?,
    };
    Some(point)
}

#[cfg(test)]
#[path = "incremental_tests.rs"]
mod incremental_tests;
