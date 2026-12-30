// @author kongweiguang

//! O(N) FNV-1a sliding-window detector for relocated code blocks across diff hunks.

use std::collections::HashMap;

use super::DiffViewRow;
use crate::diff::DiffRow;

/// Minimum consecutive trimmed non-empty lines required to classify a relocated block.
pub const MIN_MOVED_BLOCK_LINES: usize = 3;
/// Maximum combined old+new line count eligible for moved-block scanning (O(1) large-file guard).
pub const MAX_MOVED_SCAN_LINES: usize = 4_000;
/// Maximum hash-bucket candidates inspected per window to bound repetitive-line collisions.
const MAX_BUCKET_CANDIDATES: usize = 16;
/// Standard 64-bit FNV-1a offset basis.
const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// Standard 64-bit FNV-1a prime multiplier.
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One contiguous deleted-to-added relocated block match inside a diff view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovedBlockPair {
    /// Starting row index of the source (removed) stretch.
    pub removed_start: usize,
    /// Starting row index of the destination (added) stretch.
    pub added_start: usize,
    /// Number of consecutive matched lines in the relocated block.
    pub line_count: usize,
}

/// Row-indexed masks identifying lines belonging to paired relocated code blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MovedLineMask {
    /// Marks rows whose old-side content moved to another changed span.
    pub removed_rows: Vec<bool>,
    /// Marks rows whose new-side content moved from another changed span.
    pub added_rows: Vec<bool>,
    /// Paired relocated spans recorded during greedy extension.
    pub pairs: Vec<MovedBlockPair>,
}

impl MovedLineMask {
    /// Returns whether `row_idx` belongs to either side of a detected moved block.
    #[must_use]
    pub fn is_row_moved(&self, row_idx: usize) -> bool {
        self.removed_rows.get(row_idx).copied().unwrap_or(false)
            || self.added_rows.get(row_idx).copied().unwrap_or(false)
    }

    /// Returns whether `row_idx` is part of the source (deleted) side of a moved block.
    #[must_use]
    pub fn is_removed_moved(&self, row_idx: usize) -> bool {
        self.removed_rows.get(row_idx).copied().unwrap_or(false)
    }

    /// Returns whether `row_idx` is part of the destination (added) side of a moved block.
    #[must_use]
    pub fn is_added_moved(&self, row_idx: usize) -> bool {
        self.added_rows.get(row_idx).copied().unwrap_or(false)
    }

    /// Returns `true` when no moved code blocks were paired.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
}

#[derive(Clone, Copy)]
struct SideEntry<'a> {
    row_idx: usize,
    trimmed: &'a str,
}

#[derive(Clone, Copy)]
struct Candidate {
    pos: usize,
    span_end: usize,
}

struct CollectedSpans<'a> {
    old_entries: Vec<SideEntry<'a>>,
    old_spans: Vec<(usize, usize)>,
    new_entries: Vec<SideEntry<'a>>,
    new_spans: Vec<(usize, usize)>,
}

/// Detects relocated blocks across aligned `DiffViewRow` entries using O(N) FNV-1a windowing.
///
/// Indentation-only differences are normalized via `str::trim`. Files whose combined changed
/// and total line count exceeds `MAX_MOVED_SCAN_LINES` short-circuit immediately so large diffs
/// remain constant-time safe.
#[must_use]
pub fn detect_moved_blocks(rows: &[DiffViewRow]) -> MovedLineMask {
    if rows.len() > MAX_MOVED_SCAN_LINES || rows.len() < MIN_MOVED_BLOCK_LINES {
        return MovedLineMask::default();
    }
    let spans = collect_changed_spans(rows);
    if spans.old_entries.len() < MIN_MOVED_BLOCK_LINES
        || spans.new_entries.len() < MIN_MOVED_BLOCK_LINES
        || spans.old_entries.len().saturating_add(spans.new_entries.len()) > MAX_MOVED_SCAN_LINES
        || spans.old_spans.is_empty()
        || spans.new_spans.is_empty()
    {
        return MovedLineMask::default();
    }
    let buckets = build_old_buckets(&spans);
    if buckets.is_empty() {
        return MovedLineMask::default();
    }
    pair_new_spans(rows.len(), &spans, &buckets)
}

fn build_old_buckets(spans: &CollectedSpans<'_>) -> HashMap<u64, Vec<Candidate>> {
    let mut buckets: HashMap<u64, Vec<Candidate>> = HashMap::new();
    for &(start, end) in &spans.old_spans {
        if end.saturating_sub(start) < MIN_MOVED_BLOCK_LINES {
            continue;
        }
        for pos in start..=end - MIN_MOVED_BLOCK_LINES {
            let window = &spans.old_entries[pos..pos + MIN_MOVED_BLOCK_LINES];
            if !window_is_eligible(window) {
                continue;
            }
            let hash = hash_trimmed_window(window);
            let slot = buckets.entry(hash).or_default();
            if slot.len() < MAX_BUCKET_CANDIDATES {
                slot.push(Candidate { pos, span_end: end });
            }
        }
    }
    buckets
}

fn pair_new_spans(
    row_count: usize,
    spans: &CollectedSpans<'_>,
    buckets: &HashMap<u64, Vec<Candidate>>,
) -> MovedLineMask {
    let mut used_old = vec![false; spans.old_entries.len()];
    let mut used_new = vec![false; spans.new_entries.len()];
    let mut removed_rows = vec![false; row_count];
    let mut added_rows = vec![false; row_count];
    let mut pairs = Vec::new();

    for &(start, end) in &spans.new_spans {
        let mut idx = start;
        while idx + MIN_MOVED_BLOCK_LINES <= end {
            let window = &spans.new_entries[idx..idx + MIN_MOVED_BLOCK_LINES];
            if used_new[idx] || !window_is_eligible(window) {
                idx += 1;
                continue;
            }
            let Some(candidates) = buckets.get(&hash_trimmed_window(window)) else {
                idx += 1;
                continue;
            };
            let best = pick_best_candidate(spans, candidates, &used_old, &used_new, idx, end);
            if let Some((old_pos, matched_len)) = best {
                for offset in 0..matched_len {
                    used_old[old_pos + offset] = true;
                    used_new[idx + offset] = true;
                    removed_rows[spans.old_entries[old_pos + offset].row_idx] = true;
                    added_rows[spans.new_entries[idx + offset].row_idx] = true;
                }
                pairs.push(MovedBlockPair {
                    removed_start: spans.old_entries[old_pos].row_idx,
                    added_start: spans.new_entries[idx].row_idx,
                    line_count: matched_len,
                });
                idx += matched_len;
            } else {
                idx += 1;
            }
        }
    }

    if pairs.is_empty() {
        return MovedLineMask::default();
    }
    MovedLineMask {
        removed_rows,
        added_rows,
        pairs,
    }
}

fn pick_best_candidate(
    spans: &CollectedSpans<'_>,
    candidates: &[Candidate],
    used_old: &[bool],
    used_new: &[bool],
    idx: usize,
    end: usize,
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for cand in candidates {
        if used_old[cand.pos] {
            continue;
        }
        let max_len = (end - idx).min(cand.span_end - cand.pos);
        let matched_len = extend_match(
            &spans.old_entries,
            &spans.new_entries,
            used_old,
            used_new,
            cand.pos,
            idx,
            max_len,
        );
        if matched_len >= MIN_MOVED_BLOCK_LINES
            && count_non_empty(&spans.new_entries[idx..idx + matched_len]) >= MIN_MOVED_BLOCK_LINES
            && has_substantive_line(&spans.new_entries[idx..idx + matched_len])
            && best.is_none_or(|(_, best_len)| matched_len > best_len)
        {
            best = Some((cand.pos, matched_len));
        }
    }
    best
}

fn collect_changed_spans<'a>(rows: &'a [DiffViewRow]) -> CollectedSpans<'a> {
    let mut old_entries = Vec::new();
    let mut old_spans = Vec::new();
    let mut old_span_start: Option<usize> = None;

    let mut new_entries = Vec::new();
    let mut new_spans = Vec::new();
    let mut new_span_start: Option<usize> = None;

    let flush = |start: &mut Option<usize>, len: usize, spans: &mut Vec<(usize, usize)>| {
        if let Some(s) = start.take()
            && len.saturating_sub(s) >= MIN_MOVED_BLOCK_LINES
        {
            spans.push((s, len));
        }
    };

    for (row_idx, view_row) in rows.iter().enumerate() {
        let (old_line, new_line) = match view_row {
            DiffViewRow::Content {
                row: DiffRow::Removed(old),
                whitespace_ignored: false,
                ..
            } => (Some(old.text().trim()), None),
            DiffViewRow::Content {
                row: DiffRow::Added(new),
                whitespace_ignored: false,
                ..
            } => (None, Some(new.text().trim())),
            DiffViewRow::Content {
                row: DiffRow::Modified { old, new, .. },
                whitespace_ignored: false,
                ..
            } => (Some(old.text().trim()), Some(new.text().trim())),
            DiffViewRow::Content {
                row: DiffRow::Gap, ..
            } => continue,
            _ => (None, None),
        };

        if let Some(trimmed) = old_line {
            if old_span_start.is_none() {
                old_span_start = Some(old_entries.len());
            }
            old_entries.push(SideEntry { row_idx, trimmed });
        } else {
            flush(&mut old_span_start, old_entries.len(), &mut old_spans);
        }

        if let Some(trimmed) = new_line {
            if new_span_start.is_none() {
                new_span_start = Some(new_entries.len());
            }
            new_entries.push(SideEntry { row_idx, trimmed });
        } else {
            flush(&mut new_span_start, new_entries.len(), &mut new_spans);
        }
    }

    flush(&mut old_span_start, old_entries.len(), &mut old_spans);
    flush(&mut new_span_start, new_entries.len(), &mut new_spans);
    CollectedSpans {
        old_entries,
        old_spans,
        new_entries,
        new_spans,
    }
}

fn extend_match(
    old_entries: &[SideEntry<'_>],
    new_entries: &[SideEntry<'_>],
    used_old: &[bool],
    used_new: &[bool],
    old_pos: usize,
    new_pos: usize,
    max_len: usize,
) -> usize {
    let mut len = 0;
    while len < max_len
        && !used_old[old_pos + len]
        && !used_new[new_pos + len]
        // Never pair a Modified row with itself (indentation-only in-place edits).
        && old_entries[old_pos + len].row_idx != new_entries[new_pos + len].row_idx
        && old_entries[old_pos + len].trimmed == new_entries[new_pos + len].trimmed
    {
        len += 1;
    }
    len
}

fn window_is_eligible(window: &[SideEntry<'_>]) -> bool {
    count_non_empty(window) >= MIN_MOVED_BLOCK_LINES && has_substantive_line(window)
}

fn count_non_empty(entries: &[SideEntry<'_>]) -> usize {
    entries.iter().filter(|entry| !entry.trimmed.is_empty()).count()
}

fn has_substantive_line(entries: &[SideEntry<'_>]) -> bool {
    entries.iter().any(|entry| entry.trimmed.len() >= 4)
}

fn hash_trimmed_window(window: &[SideEntry<'_>]) -> u64 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for entry in window {
        for &byte in entry.trimmed.as_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV1A_PRIME);
        }
        hash ^= 0_u64;
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash
}
