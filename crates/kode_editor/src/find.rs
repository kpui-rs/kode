// @author kongweiguang
#![deny(unsafe_code)]

//! In-file Find & Replace engine with linear-time regex, bounded lookaround/backref backtracking,
//! `>10 MiB` async chunked streaming, non-destructive `FilterLinesProjection`, and atomic replace.

mod backtrack;
mod filter_lines;
mod matcher;
mod replace;
mod worker;

#[cfg(test)]
mod tests;

pub use self::filter_lines::{FilterLinesProjection, HiddenLineGap};
pub use self::matcher::{
    BACKTRACK_LIMIT, BACKTRACK_TIMEOUT_MS, CompiledMatcher, FindError, FindOptions, MatchSpan,
    expand_replacement, preserve_case,
};
pub use self::replace::{
    ReplaceEdit, ReplacePlan, apply_replace_plan, plan_replace_all, plan_replace_one,
};
pub use self::worker::{
    ASYNC_STREAM_THRESHOLD_BYTES, FIND_BATCH_MATCH_LIMIT, FIND_BATCH_TIME_BUDGET_MS,
    FIND_DEBOUNCE_MS, FindBarState, FindCancelToken, FindProgressBatch, FindStatus,
    FindStreamScanner, MAX_EXACT_MATCHES, MAX_HISTORY_ENTRIES,
};

/// Maximum number of compressed segments pushed to the Overview Ruler `Mark Lane`.
pub const MAX_OVERVIEW_RULER_MARKS: usize = 512;

/// Compressed normalized (`0.0..=1.0`) vertical segment drawn inside the scrollbar `Mark Lane`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RulerMarkSegment {
    /// Normalized start position (`0.0..=1.0`) along document length.
    pub start_ratio: f32,
    /// Normalized end position (`>= start_ratio`, `<= 1.0`).
    pub end_ratio: f32,
    /// Whether this segment contains the currently active match.
    pub is_active: bool,
}

/// Read-only highlight snapshot consumed by the editor view and Overview Ruler `Mark Lane`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindHighlightSnapshot {
    /// Currently focused match span, if any.
    pub active_match: Option<MatchSpan>,
    /// All non-active matches intersecting the visible viewport byte window.
    pub visible_matches: Vec<MatchSpan>,
    /// Compressed full-document marks (`<= 512` segments) for the scrollbar `Mark Lane`.
    pub ruler_marks: Vec<RulerMarkSegment>,
}

/// Builds a viewport-sliced highlight snapshot plus compressed `<= 512` Overview Ruler marks.
#[must_use]
pub fn build_highlight_snapshot(
    state: &FindBarState,
    viewport_start: u64,
    viewport_end: u64,
    doc_len_bytes: u64,
) -> FindHighlightSnapshot {
    let matches = state.matches();
    let active_match = state.active_match();
    let lo = matches.partition_point(|m| m.end_byte <= viewport_start);
    let mut visible_matches = Vec::new();
    for m in &matches[lo..] {
        if m.start_byte >= viewport_end {
            break;
        }
        if active_match != Some(*m) {
            visible_matches.push(*m);
        }
    }
    let ruler_marks = compress_ruler_marks(matches, active_match, doc_len_bytes);
    FindHighlightSnapshot {
        active_match,
        visible_matches,
        ruler_marks,
    }
}

/// Compresses arbitrary match lists into at most `MAX_OVERVIEW_RULER_MARKS` (`512`) segments.
fn compress_ruler_marks(
    matches: &[MatchSpan],
    active_match: Option<MatchSpan>,
    doc_len_bytes: u64,
) -> Vec<RulerMarkSegment> {
    if matches.is_empty() || doc_len_bytes == 0 {
        return Vec::new();
    }
    let inv = 1.0 / (doc_len_bytes as f64);
    let mut buckets: [Option<(f32, f32, bool)>; MAX_OVERVIEW_RULER_MARKS] =
        [None; MAX_OVERVIEW_RULER_MARKS];
    for m in matches {
        let ratio = ((m.start_byte as f64) * inv).clamp(0.0, 1.0) as f32;
        let end_ratio = ((m.end_byte.max(m.start_byte) as f64) * inv).clamp(ratio as f64, 1.0) as f32;
        let idx = ((ratio * (MAX_OVERVIEW_RULER_MARKS as f32 - 1.0)).round() as usize)
            .min(MAX_OVERVIEW_RULER_MARKS - 1);
        let is_active = active_match == Some(*m);
        buckets[idx] = match buckets[idx] {
            None => Some((ratio, end_ratio, is_active)),
            Some((s, e, a)) => Some((s.min(ratio), e.max(end_ratio), a || is_active)),
        };
    }
    buckets
        .into_iter()
        .flatten()
        .map(|(start_ratio, end_ratio, is_active)| RulerMarkSegment {
            start_ratio,
            end_ratio,
            is_active,
        })
        .collect()
}
