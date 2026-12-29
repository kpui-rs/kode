// @author kongweiguang
#![deny(unsafe_code)]

//! Pure three-text `(head, index, work)` line-level staging, unstaging, and reverting synthesis.
//!
//! Modeled after the three-text index synthesis approach: staging computes edits from `index` to
//! `work` and applies only the chosen lines onto `index`; unstaging computes edits from `head` to
//! `index` and reverts only the chosen lines back toward `head`. Unrelated staged edits and exact
//! line terminators (`\n`, `\r\n`, or missing EOF newline) are preserved verbatim.

use std::collections::BTreeSet;
use std::ops::Range;

use super::algorithm::{DiffOp, diff_ops};

/// One selectable line inside a diff view, identified by side and 0-based line index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StageLine {
    /// Line on the old side (`head` or `index`): staging it stages the deletion.
    Old(usize),
    /// Line on the new side (`work` or `index`): staging it stages the addition.
    New(usize),
}

/// Relative line offsets within a single hunk that should be kept from the old or new side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineSelection {
    /// Relative offsets within `hunk.old` kept from the old side.
    pub old: BTreeSet<usize>,
    /// Relative offsets within `hunk.new` kept from the new side.
    pub new: BTreeSet<usize>,
}

/// Per-hunk synthesis decision returned by [`staged_picks`] or passed into [`pick_changes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StagingPick {
    /// Adopt the entire hunk from the new side.
    Apply,
    /// Keep the entire hunk from the old side.
    Skip,
    /// Mix individual old/new lines inside the hunk.
    Lines(LineSelection),
}

/// Contiguous changed line span between two raw line slices (0-based half-open ranges).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineHunk {
    /// Line range on the old side.
    pub old: Range<usize>,
    /// Line range on the new side.
    pub new: Range<usize>,
}

/// Computes contiguous changed line hunks preserving exact line terminators.
#[must_use]
pub fn diff_line_hunks(old: &str, new: &str) -> Vec<LineHunk> {
    let old_lines = split_exact_lines(old);
    let new_lines = split_exact_lines(new);
    let ops = compute_line_ops(&old_lines, &new_lines);
    let mut hunks = Vec::new();
    let mut old_start = 0_usize;
    let mut new_start = 0_usize;
    let mut cur_old: Option<Range<usize>> = None;
    let mut cur_new: Option<Range<usize>> = None;
    for op in ops {
        match op {
            DiffOp::Equal { old, new } => {
                if let (Some(o), Some(n)) = (cur_old.take(), cur_new.take()) {
                    hunks.push(LineHunk { old: o, new: n });
                }
                old_start = old + 1;
                new_start = new + 1;
            }
            DiffOp::Delete { old } => {
                let o = cur_old.get_or_insert(old..old);
                o.end = old + 1;
                let _ = cur_new.get_or_insert(new_start..new_start);
            }
            DiffOp::Insert { new } => {
                let _ = cur_old.get_or_insert(old_start..old_start);
                let n = cur_new.get_or_insert(new..new);
                n.end = new + 1;
            }
        }
    }
    if let (Some(o), Some(n)) = (cur_old, cur_new) {
        hunks.push(LineHunk { old: o, new: n });
    }
    hunks
}

/// Reports the staged status of each `head -> work` hunk inside `index`.
#[must_use]
pub fn staged_picks(head: &str, index: &str, work: &str, hunks: &[LineHunk]) -> Vec<StagingPick> {
    let staged = diff_line_hunks(head, index);
    let unstaged = diff_line_hunks(index, work);
    hunks
        .iter()
        .map(|hunk| {
            let old: BTreeSet<usize> = (0..hunk.old.len())
                .filter(|k| !covers(&staged, hunk.old.start + k, true))
                .collect();
            let new: BTreeSet<usize> = (0..hunk.new.len())
                .filter(|k| covers(&unstaged, hunk.new.start + k, false))
                .collect();
            if old.is_empty() && new.is_empty() {
                StagingPick::Apply
            } else if old.len() == hunk.old.len() && new.len() == hunk.new.len() {
                StagingPick::Skip
            } else {
                StagingPick::Lines(LineSelection { old, new })
            }
        })
        .collect()
}

/// Synthesizes a new `index` text by staging only `selected` lines from `head <-> work`.
///
/// Any already-staged changes outside the selected lines are preserved untouched in `index`.
#[must_use]
pub fn synthesize_stage_lines(
    head: &str,
    index: &str,
    work: &str,
    selected: &BTreeSet<StageLine>,
) -> String {
    if selected.is_empty() {
        return index.to_owned();
    }
    let staged = diff_line_hunks(head, index);
    let unstaged = diff_line_hunks(index, work);
    let mapped_old: BTreeSet<usize> = selected
        .iter()
        .filter_map(|line| match *line {
            StageLine::Old(at) => carried(&staged, at, true),
            StageLine::New(_) => None,
        })
        .collect();
    let selected_new: BTreeSet<usize> = selected
        .iter()
        .filter_map(|line| match *line {
            StageLine::New(at) => Some(at),
            StageLine::Old(_) => None,
        })
        .collect();
    pick_changes_from_hunks(index, work, &unstaged, |h| {
        pick_take_subset(h, &mapped_old, &selected_new)
    })
}

/// Synthesizes a new `index` text by unstaging only `selected` lines from `head <-> work`.
///
/// Unrelated staged changes in `index` and unstaged edits in `work` remain untouched.
#[must_use]
pub fn synthesize_unstage_lines(
    head: &str,
    index: &str,
    work: &str,
    selected: &BTreeSet<StageLine>,
) -> String {
    if selected.is_empty() {
        return index.to_owned();
    }
    let staged = diff_line_hunks(head, index);
    let unstaged = diff_line_hunks(index, work);
    let selected_old: BTreeSet<usize> = selected
        .iter()
        .filter_map(|line| match *line {
            StageLine::Old(at) => Some(at),
            StageLine::New(_) => None,
        })
        .collect();
    let mapped_new: BTreeSet<usize> = selected
        .iter()
        .filter_map(|line| match *line {
            StageLine::New(at) => carried(&unstaged, at, false),
            StageLine::Old(_) => None,
        })
        .collect();
    pick_changes_from_hunks(head, index, &staged, |h| {
        pick_drop_subset(h, &selected_old, &mapped_new)
    })
}

/// Applies only `selected` lines from `old -> new` onto `old` (used for staging `Index -> Worktree`).
#[must_use]
pub fn take_selected_lines(old: &str, new: &str, selected: &BTreeSet<StageLine>) -> String {
    if selected.is_empty() {
        return old.to_owned();
    }
    let hunks = diff_line_hunks(old, new);
    let old_set: BTreeSet<usize> = selected
        .iter()
        .filter_map(|l| match *l {
            StageLine::Old(at) => Some(at),
            StageLine::New(_) => None,
        })
        .collect();
    let new_set: BTreeSet<usize> = selected
        .iter()
        .filter_map(|l| match *l {
            StageLine::New(at) => Some(at),
            StageLine::Old(_) => None,
        })
        .collect();
    pick_changes_from_hunks(old, new, &hunks, |h| pick_take_subset(h, &old_set, &new_set))
}

/// Reverts only `selected` lines from `old -> new` back to `old` (used for unstage and worktree revert).
#[must_use]
pub fn drop_selected_lines(old: &str, new: &str, selected: &BTreeSet<StageLine>) -> String {
    if selected.is_empty() {
        return new.to_owned();
    }
    let hunks = diff_line_hunks(old, new);
    let old_set: BTreeSet<usize> = selected
        .iter()
        .filter_map(|l| match *l {
            StageLine::Old(at) => Some(at),
            StageLine::New(_) => None,
        })
        .collect();
    let new_set: BTreeSet<usize> = selected
        .iter()
        .filter_map(|l| match *l {
            StageLine::New(at) => Some(at),
            StageLine::Old(_) => None,
        })
        .collect();
    pick_changes_from_hunks(old, new, &hunks, |h| pick_drop_subset(h, &old_set, &new_set))
}

/// Reconstructs a text between `old` and `new` according to per-hunk [`StagingPick`] decisions.
#[must_use]
pub fn pick_changes(old: &str, new: &str, choose: impl Fn(&LineHunk) -> StagingPick) -> String {
    let hunks = diff_line_hunks(old, new);
    pick_changes_from_hunks(old, new, &hunks, choose)
}

fn pick_changes_from_hunks(
    old: &str,
    new: &str,
    hunks: &[LineHunk],
    choose: impl Fn(&LineHunk) -> StagingPick,
) -> String {
    let old_lines = split_exact_lines(old);
    let new_lines = split_exact_lines(new);
    let mut out = String::with_capacity(old.len().max(new.len()));
    let mut old_cursor = 0_usize;
    for hunk in hunks {
        for line in &old_lines[old_cursor..hunk.old.start] {
            out.push_str(line);
        }
        match choose(hunk) {
            StagingPick::Skip => {
                for line in &old_lines[hunk.old.clone()] {
                    out.push_str(line);
                }
            }
            StagingPick::Apply => {
                for line in &new_lines[hunk.new.clone()] {
                    out.push_str(line);
                }
            }
            StagingPick::Lines(set) => {
                for (offset, line) in old_lines[hunk.old.clone()].iter().enumerate() {
                    if set.old.contains(&offset) {
                        out.push_str(line);
                    }
                }
                for (offset, line) in new_lines[hunk.new.clone()].iter().enumerate() {
                    if set.new.contains(&offset) {
                        out.push_str(line);
                    }
                }
            }
        }
        old_cursor = hunk.old.end;
    }
    for line in &old_lines[old_cursor..] {
        out.push_str(line);
    }
    out
}

/// Builds a take-subset pick: unselected old lines stay, selected new lines are added.
fn pick_take_subset(
    hunk: &LineHunk,
    selected_old: &BTreeSet<usize>,
    selected_new: &BTreeSet<usize>,
) -> StagingPick {
    let old_keep: BTreeSet<usize> = (0..hunk.old.len())
        .filter(|offset| !selected_old.contains(&(hunk.old.start + offset)))
        .collect();
    let new_keep: BTreeSet<usize> = (0..hunk.new.len())
        .filter(|offset| selected_new.contains(&(hunk.new.start + offset)))
        .collect();
    if old_keep.len() == hunk.old.len() && new_keep.is_empty() {
        StagingPick::Skip
    } else if old_keep.is_empty() && new_keep.len() == hunk.new.len() {
        StagingPick::Apply
    } else {
        StagingPick::Lines(LineSelection {
            old: old_keep,
            new: new_keep,
        })
    }
}

/// Builds a drop-subset pick: selected old lines are restored, unselected new lines stay.
fn pick_drop_subset(
    hunk: &LineHunk,
    selected_old: &BTreeSet<usize>,
    selected_new: &BTreeSet<usize>,
) -> StagingPick {
    let old_keep: BTreeSet<usize> = (0..hunk.old.len())
        .filter(|offset| selected_old.contains(&(hunk.old.start + offset)))
        .collect();
    let new_keep: BTreeSet<usize> = (0..hunk.new.len())
        .filter(|offset| !selected_new.contains(&(hunk.new.start + offset)))
        .collect();
    if old_keep.is_empty() && new_keep.len() == hunk.new.len() {
        StagingPick::Apply
    } else if old_keep.len() == hunk.old.len() && new_keep.is_empty() {
        StagingPick::Skip
    } else {
        StagingPick::Lines(LineSelection {
            old: old_keep,
            new: new_keep,
        })
    }
}

fn covers(hunks: &[LineHunk], line: usize, old: bool) -> bool {
    hunks.iter().any(|h| {
        let range = if old { &h.old } else { &h.new };
        range.contains(&line)
    })
}

/// Translates a line number across `hunks`, returning `None` if that line lies inside a hunk.
fn carried(hunks: &[LineHunk], line: usize, forward: bool) -> Option<usize> {
    let mut at = line;
    for h in hunks {
        let (from, to) = if forward {
            (&h.old, &h.new)
        } else {
            (&h.new, &h.old)
        };
        if line < from.start {
            break;
        }
        if line < from.end {
            return None;
        }
        at = at.saturating_add(to.len()).saturating_sub(from.len());
    }
    Some(at)
}

/// Splits text into exact line slices including their original line terminator.
fn split_exact_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0_usize;
    for (idx, _) in text.match_indices('\n') {
        let end = idx + 1;
        out.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Uses bounded Myers diff first, falling back to prefix/suffix LCS DP for larger edits.
fn compute_line_ops(old: &[&str], new: &[&str]) -> Vec<DiffOp> {
    if let Some(ops) = diff_ops(old, new) {
        return ops;
    }
    let mut prefix = 0_usize;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0_usize;
    while suffix < (old.len() - prefix)
        && suffix < (new.len() - prefix)
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mid_old = &old[prefix..old.len() - suffix];
    let mid_new = &new[prefix..new.len() - suffix];
    let mut ops = Vec::with_capacity(old.len() + new.len());
    for i in 0..prefix {
        ops.push(DiffOp::Equal { old: i, new: i });
    }
    let m = mid_old.len();
    let n = mid_new.len();
    if m.saturating_mul(n) <= 4_000_000 {
        let stride = n + 1;
        let mut dp = vec![0_u32; (m + 1) * stride];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i * stride + j] = if mid_old[i] == mid_new[j] {
                    dp[(i + 1) * stride + j + 1] + 1
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0_usize, 0_usize);
        while i < m && j < n {
            if mid_old[i] == mid_new[j] {
                ops.push(DiffOp::Equal {
                    old: prefix + i,
                    new: prefix + j,
                });
                i += 1;
                j += 1;
            } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
                ops.push(DiffOp::Delete { old: prefix + i });
                i += 1;
            } else {
                ops.push(DiffOp::Insert { new: prefix + j });
                j += 1;
            }
        }
        while i < m {
            ops.push(DiffOp::Delete { old: prefix + i });
            i += 1;
        }
        while j < n {
            ops.push(DiffOp::Insert { new: prefix + j });
            j += 1;
        }
    } else {
        for i in 0..m {
            ops.push(DiffOp::Delete { old: prefix + i });
        }
        for j in 0..n {
            ops.push(DiffOp::Insert { new: prefix + j });
        }
    }
    let tail_old = old.len() - suffix;
    let tail_new = new.len() - suffix;
    for k in 0..suffix {
        ops.push(DiffOp::Equal {
            old: tail_old + k,
            new: tail_new + k,
        });
    }
    ops
}

#[cfg(test)]
#[path = "staging_tests.rs"]
mod tests;
