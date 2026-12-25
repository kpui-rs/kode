// @author kongweiguang
#![deny(unsafe_code)]

//! Real LCS/diff3 three-way line alignment avoiding false conflicts after insertions or deletions.

use super::{ConflictChunkState, ConflictResolution, MergeChunk};

/// Compact per-base-line edit bucket derived from LCS alignment against `base`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SideDelta {
    /// Lines inserted strictly before `base[k]` (index `base.len()` stores trailing insertions).
    insert_before: Vec<Vec<String>>,
    /// For each `base[k]`: `None` if untouched, `Some(replacement)` if deleted/replaced.
    replaced: Vec<Option<Vec<String>>>,
}

impl SideDelta {
    fn from_diff(base: &[String], side: &[String]) -> Self {
        let mut insert_before = vec![Vec::new(); base.len() + 1];
        let mut replaced: Vec<Option<Vec<String>>> = vec![None; base.len()];
        let ops = diff_line_ops(base, side);
        let mut bi = 0_usize;
        let mut i = 0_usize;
        while i < ops.len() {
            match ops[i] {
                Op::Equal(old_idx) => {
                    bi = old_idx + 1;
                    i += 1;
                }
                Op::Remove(_) | Op::Add(_) => {
                    let start_base = bi;
                    let mut removed = Vec::new();
                    let mut added = Vec::new();
                    while i < ops.len() {
                        match ops[i] {
                            Op::Equal(_) => break,
                            Op::Remove(oi) => {
                                removed.push(oi);
                                bi = oi + 1;
                                i += 1;
                            }
                            Op::Add(ni) => {
                                added.push(side[ni].clone());
                                i += 1;
                            }
                        }
                    }
                    if removed.is_empty() {
                        // Pure insertion attaches to gap `start_base`.
                        insert_before[start_base].extend(added);
                    } else {
                        // Replacement/deletion attaches replacement lines to first removed base index.
                        let first = removed[0];
                        replaced[first] = Some(added);
                        for &other in &removed[1..] {
                            replaced[other] = Some(Vec::new());
                        }
                    }
                }
            }
        }
        Self {
            insert_before,
            replaced,
        }
    }
}

/// Aligns `base`, `current`, and `incoming` via LCS/diff3 edit spans.
///
/// Insertions at line `0` in `current` and edits at the tail in `incoming` produce zero false
/// conflicts: each non-overlapping hunk becomes `LocalOnly` or `IncomingOnly`.
pub(super) fn build_three_way_chunks(base: &[String], current: &[String], incoming: &[String]) -> Vec<MergeChunk> {
    let cur_delta = SideDelta::from_diff(base, current);
    let inc_delta = SideDelta::from_diff(base, incoming);
    let mut chunks = Vec::new();
    let mut conflict_id = 0_usize;
    let mut eq_buf: Vec<String> = Vec::new();

    let flush_eq = |buf: &mut Vec<String>, out: &mut Vec<MergeChunk>| {
        if !buf.is_empty() {
            out.push(MergeChunk::Equal(std::mem::take(buf)));
        }
    };

    let mut k = 0_usize;
    while k <= base.len() {
        let ci = &cur_delta.insert_before[k];
        let ii = &inc_delta.insert_before[k];
        if !ci.is_empty() || !ii.is_empty() {
            flush_eq(&mut eq_buf, &mut chunks);
            push_gap_insertions(ci, ii, &mut conflict_id, &mut chunks);
        }
        if k == base.len() {
            break;
        }
        if cur_delta.replaced[k].is_none() && inc_delta.replaced[k].is_none() {
            eq_buf.push(base[k].clone());
            k += 1;
            continue;
        }
        flush_eq(&mut eq_buf, &mut chunks);
        let start = k;
        while k < base.len()
            && (cur_delta.replaced[k].is_some() || inc_delta.replaced[k].is_some())
        {
            k += 1;
        }
        push_base_span(base, &cur_delta.replaced, &inc_delta.replaced, start, k, &mut conflict_id, &mut chunks);
    }
    flush_eq(&mut eq_buf, &mut chunks);
    chunks
}

fn push_gap_insertions(
    ci: &[String],
    ii: &[String],
    conflict_id: &mut usize,
    out: &mut Vec<MergeChunk>,
) {
    if !ci.is_empty() && ii.is_empty() {
        out.push(MergeChunk::LocalOnly {
            current_lines: ci.to_vec(),
            applied: false,
        });
    } else if ci.is_empty() && !ii.is_empty() {
        out.push(MergeChunk::IncomingOnly {
            incoming_lines: ii.to_vec(),
            applied: false,
        });
    } else if ci == ii {
        out.push(MergeChunk::Equal(ci.to_vec()));
    } else {
        out.push(MergeChunk::Conflict(ConflictChunkState {
            id: *conflict_id,
            base_lines: Vec::new(),
            current_lines: ci.to_vec(),
            incoming_lines: ii.to_vec(),
            resolution: ConflictResolution::Unresolved,
        }));
        *conflict_id += 1;
    }
}

fn push_base_span(
    base: &[String],
    cur_rep: &[Option<Vec<String>>],
    inc_rep: &[Option<Vec<String>>],
    start: usize,
    end: usize,
    conflict_id: &mut usize,
    out: &mut Vec<MergeChunk>,
) {
    let cur_changed = (start..end).any(|j| cur_rep[j].is_some());
    let inc_changed = (start..end).any(|j| inc_rep[j].is_some());
    let base_slice: Vec<String> = base[start..end].to_vec();
    let cur_lines = reconstruct_span(base, cur_rep, start, end);
    let inc_lines = reconstruct_span(base, inc_rep, start, end);
    if cur_changed && !inc_changed {
        out.push(MergeChunk::LocalOnly {
            current_lines: cur_lines,
            applied: false,
        });
    } else if !cur_changed && inc_changed {
        out.push(MergeChunk::IncomingOnly {
            incoming_lines: inc_lines,
            applied: false,
        });
    } else if cur_lines == inc_lines {
        if !cur_lines.is_empty() {
            out.push(MergeChunk::Equal(cur_lines));
        }
    } else {
        out.push(MergeChunk::Conflict(ConflictChunkState {
            id: *conflict_id,
            base_lines: base_slice,
            current_lines: cur_lines,
            incoming_lines: inc_lines,
            resolution: ConflictResolution::Unresolved,
        }));
        *conflict_id += 1;
    }
}

fn reconstruct_span(
    base: &[String],
    replaced: &[Option<Vec<String>>],
    start: usize,
    end: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    for j in start..end {
        match &replaced[j] {
            None => out.push(base[j].clone()),
            Some(rep) => out.extend(rep.iter().cloned()),
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Equal(usize),
    Remove(usize),
    Add(usize),
}

fn diff_line_ops(old: &[String], new: &[String]) -> Vec<Op> {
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
    for idx in 0..prefix {
        ops.push(Op::Equal(idx));
    }
    let (m, n) = (mid_old.len(), mid_new.len());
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
                ops.push(Op::Equal(prefix + i));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
                ops.push(Op::Remove(prefix + i));
                i += 1;
            } else {
                ops.push(Op::Add(prefix + j));
                j += 1;
            }
        }
        while i < m {
            ops.push(Op::Remove(prefix + i));
            i += 1;
        }
        while j < n {
            ops.push(Op::Add(prefix + j));
            j += 1;
        }
    } else {
        for i in 0..m {
            ops.push(Op::Remove(prefix + i));
        }
        for j in 0..n {
            ops.push(Op::Add(prefix + j));
        }
    }
    let tail_old = old.len() - suffix;
    for k in 0..suffix {
        ops.push(Op::Equal(tail_old + k));
    }
    ops
}
