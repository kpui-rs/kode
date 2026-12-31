// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-cursor full-line deletion planner used by [`super::SelectionSet::edit_each`].

use super::planners::{clamp_char_boundary, lines_byte_span, merge_line_groups};
use super::{CursorId, CursorRange, PlannedUnit};

/// Builds non-overlapping full-line deletion units for all active selections.
///
/// Adjacent line groups are coalesced before line-break expansion so deleting two neighboring
/// lines (including the final line without a trailing newline) never emits overlapping spans.
pub(super) fn plan_delete_line_units(
    text: &str,
    selections: &[CursorRange],
    primary_idx: usize,
) -> Vec<PlannedUnit> {
    if text.is_empty() || selections.is_empty() {
        return Vec::new();
    }
    let raw_groups = merge_line_groups(text, selections, primary_idx);
    let mut groups: Vec<(usize, usize, CursorId, bool)> = Vec::with_capacity(raw_groups.len());
    for (first, last, group_id, is_primary, _, _) in raw_groups {
        if let Some(prev) = groups.last_mut()
            && first <= prev.1.saturating_add(1)
        {
            prev.1 = prev.1.max(last);
            if is_primary {
                prev.2 = group_id;
                prev.3 = true;
            }
            continue;
        }
        groups.push((first, last, group_id, is_primary));
    }

    groups
        .into_iter()
        .map(|(first, last, group_id, is_primary)| {
            let (block_start, block_end) = lines_byte_span(text, first, last);
            let (del_start, del_end) = expand_to_line_break(text, block_start, block_end);
            PlannedUnit {
                start: del_start,
                end: del_end,
                replacement: String::new(),
                result_cursor: (0, 0),
                primary_id: group_id,
                is_primary,
            }
        })
        .collect()
}

fn expand_to_line_break(text: &str, block_start: usize, block_end: usize) -> (usize, usize) {
    let s = clamp_char_boundary(text, block_start);
    let e = clamp_char_boundary(text, block_end).max(s);
    let bytes = text.as_bytes();
    // Prefer removing the trailing newline after the block so subsequent lines shift cleanly.
    if bytes.get(e) == Some(&b'\r') && bytes.get(e + 1) == Some(&b'\n') {
        return (s, e + 2);
    }
    if bytes.get(e) == Some(&b'\n') {
        return (s, e + 1);
    }
    // When deleting the final line with no trailing newline, consume the preceding separator.
    if s >= 2 && bytes[s - 2] == b'\r' && bytes[s - 1] == b'\n' {
        return (s - 2, e);
    }
    if s >= 1 && bytes[s - 1] == b'\n' {
        return (s - 1, e);
    }
    (s, e)
}
