// @author kongweiguang

//! Bounded Myers line comparison and UTF-8-safe intraline change slices.

use super::model::IntralineChange;

const MAX_EDIT_DISTANCE: usize = 256;
const MAX_TRACE_CELLS: usize = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DiffOp {
    Equal { old: usize, new: usize },
    Delete { old: usize },
    Insert { new: usize },
}

/// Produces an edit script or declines work before the trace can grow without bound.
pub(super) fn diff_ops(old: &[&str], new: &[&str]) -> Option<Vec<DiffOp>> {
    let n = isize::try_from(old.len()).ok()?;
    let m = isize::try_from(new.len()).ok()?;
    let max = usize::try_from(n.checked_add(m)?).ok()?;
    let vector_len = max.checked_mul(2)?.checked_add(3)?;
    let offset = max.checked_add(1)?;
    let mut furthest = vec![-1_isize; vector_len];
    let start_slot = offset.checked_add(1)?;
    *furthest.get_mut(start_slot)? = 0;
    let mut trace = Vec::<Vec<isize>>::new();
    let mut trace_cells = 0_usize;
    let mut found_distance = None;

    for distance in 0..=max.min(MAX_EDIT_DISTANCE) {
        let distance_signed = isize::try_from(distance).ok()?;
        let mut diagonal = -distance_signed;
        while diagonal <= distance_signed {
            let slot = diagonal_slot(offset, diagonal, vector_len)?;
            let x = choose_x(&furthest, slot, diagonal, distance_signed)?;
            let mut next_x = x;
            let mut next_y = next_x.checked_sub(diagonal)?;
            while next_x < n
                && next_y < m
                && old.get(usize::try_from(next_x).ok()?)?
                    == new.get(usize::try_from(next_y).ok()?)?
            {
                next_x += 1;
                next_y += 1;
            }
            *furthest.get_mut(slot)? = next_x;
            if next_x >= n && next_y >= m {
                found_distance = Some(distance);
                break;
            }
            diagonal = diagonal.checked_add(2)?;
        }
        trace_cells = trace_cells.checked_add(vector_len)?;
        if trace_cells > MAX_TRACE_CELLS {
            return None;
        }
        trace.push(furthest.clone());
        if found_distance.is_some() {
            break;
        }
    }

    backtrack(&trace, found_distance?, old.len(), new.len(), offset)
}

/// Picks the insertion or deletion predecessor for one Myers diagonal.
fn choose_x(furthest: &[isize], slot: usize, diagonal: isize, distance: isize) -> Option<isize> {
    if diagonal == -distance
        || (diagonal != distance
            && *furthest.get(slot.checked_sub(1)?)? < *furthest.get(slot + 1)?)
    {
        furthest.get(slot + 1).copied()
    } else {
        furthest.get(slot.checked_sub(1)?)?.checked_add(1)
    }
}

/// Converts a signed diagonal into a checked vector position.
fn diagonal_slot(offset: usize, diagonal: isize, vector_len: usize) -> Option<usize> {
    let position = isize::try_from(offset).ok()?.checked_add(diagonal)?;
    let position = usize::try_from(position).ok()?;
    (position < vector_len).then_some(position)
}

/// Reconstructs the shortest edit script from saved furthest-reaching frontiers.
fn backtrack(
    trace: &[Vec<isize>],
    distance: usize,
    old_len: usize,
    new_len: usize,
    offset: usize,
) -> Option<Vec<DiffOp>> {
    let mut x = isize::try_from(old_len).ok()?;
    let mut y = isize::try_from(new_len).ok()?;
    let mut reversed = Vec::with_capacity(old_len.saturating_add(new_len));
    for depth in (1..=distance).rev() {
        let frontier = trace.get(depth - 1)?;
        let diagonal = x.checked_sub(y)?;
        let depth_signed = isize::try_from(depth).ok()?;
        let slot = diagonal_slot(offset, diagonal, frontier.len())?;
        let previous_diagonal = if diagonal == -depth_signed
            || (diagonal != depth_signed
                && *frontier.get(slot.checked_sub(1)?)? < *frontier.get(slot + 1)?)
        {
            diagonal.checked_add(1)?
        } else {
            diagonal.checked_sub(1)?
        };
        let previous_slot = diagonal_slot(offset, previous_diagonal, frontier.len())?;
        let previous_x = *frontier.get(previous_slot)?;
        let previous_y = previous_x.checked_sub(previous_diagonal)?;
        while x > previous_x && y > previous_y {
            reversed.push(DiffOp::Equal {
                old: usize::try_from(x - 1).ok()?,
                new: usize::try_from(y - 1).ok()?,
            });
            x -= 1;
            y -= 1;
        }
        if x == previous_x {
            reversed.push(DiffOp::Insert {
                new: usize::try_from(y - 1).ok()?,
            });
            y -= 1;
        } else {
            reversed.push(DiffOp::Delete {
                old: usize::try_from(x - 1).ok()?,
            });
            x -= 1;
        }
    }
    while x > 0 && y > 0 {
        reversed.push(DiffOp::Equal {
            old: usize::try_from(x - 1).ok()?,
            new: usize::try_from(y - 1).ok()?,
        });
        x -= 1;
        y -= 1;
    }
    while x > 0 {
        reversed.push(DiffOp::Delete {
            old: usize::try_from(x - 1).ok()?,
        });
        x -= 1;
    }
    while y > 0 {
        reversed.push(DiffOp::Insert {
            new: usize::try_from(y - 1).ok()?,
        });
        y -= 1;
    }
    reversed.reverse();
    Some(reversed)
}

/// Finds the minimal differing byte interval while keeping both endpoints on UTF-8 boundaries.
pub(super) fn intraline_changes(old: &str, new: &str) -> Vec<IntralineChange> {
    let prefix = common_prefix_bytes(old, new);
    let old_tail = old.get(prefix..).unwrap_or("");
    let new_tail = new.get(prefix..).unwrap_or("");
    let suffix = common_suffix_bytes(old_tail, new_tail);
    let old_end = old.len().saturating_sub(suffix);
    let new_end = new.len().saturating_sub(suffix);
    if prefix == old_end && prefix == new_end {
        Vec::new()
    } else {
        vec![IntralineChange {
            old: prefix..old_end,
            new: prefix..new_end,
        }]
    }
}

/// Counts the common prefix without splitting a UTF-8 scalar value.
fn common_prefix_bytes(left: &str, right: &str) -> usize {
    left.char_indices()
        .zip(right.char_indices())
        .take_while(|((_, a), (_, b))| a == b)
        .map(|((index, character), _)| index + character.len_utf8())
        .last()
        .unwrap_or(0)
}

/// Counts the common suffix without overlapping the already matched prefix.
fn common_suffix_bytes(left: &str, right: &str) -> usize {
    left.chars()
        .rev()
        .zip(right.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(character, _)| character.len_utf8())
        .sum::<usize>()
        .min(left.len())
        .min(right.len())
}
