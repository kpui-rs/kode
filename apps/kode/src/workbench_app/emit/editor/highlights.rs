// @author kongweiguang
#![deny(unsafe_code)]
//! Deterministic multi-layer `TextHighlight` composer honoring priority and grapheme bounds.
pub(crate) mod diagnostics;

use super::highlight_styles::EditorHighlightStyles;
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::model::EditorLineView;
use kpui::MAX_HIGHLIGHTS_PER_SCOPE;
use kpui::prelude::{StyleId, TextHighlight, TextHighlightKind};
use kpui::types::text_span::compute_grapheme_boundaries;
/// Rainbow bracket colorization is opt-in and off by default; only the caret-matched bracket
/// pair (`HighlightLayer::BracketMatch`) paints in the default editor experience.
pub(crate) const RAINBOW_BRACKETS_ENABLED_BY_DEFAULT: bool = false;
const _: () = assert!(!RAINBOW_BRACKETS_ENABLED_BY_DEFAULT);
/// Priority-ordered editor highlight layers (`WordOccurrence < FindAll < FindActive < BracketMatch < Selection < Diagnostics`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum HighlightLayer {
    WordOccurrence = 0,
    FindAll = 1,
    FindActive = 2,
    BracketMatch = 3,
    Selection = 4,
    DiagnosticHint = 5,
    DiagnosticInfo = 6,
    DiagnosticWarning = 7,
    DiagnosticError = 8,
    HoverLink = 9,
}
impl HighlightLayer {
    /// Returns the KPUI decoration kind for this layer.
    pub(crate) const fn kind(self) -> TextHighlightKind {
        match self {
            Self::WordOccurrence
            | Self::FindAll
            | Self::FindActive
            | Self::BracketMatch
            | Self::Selection => TextHighlightKind::Background,
            Self::HoverLink | Self::DiagnosticHint | Self::DiagnosticInfo | Self::DiagnosticWarning => TextHighlightKind::Underline,
            Self::DiagnosticError => TextHighlightKind::Squiggle,
        }
    }
    /// Returns whether this layer paints behind glyphs as a background band.
    const fn is_background(self) -> bool {
        matches!(
            self,
            Self::WordOccurrence
                | Self::FindAll
                | Self::FindActive
                | Self::BracketMatch
                | Self::Selection
        )
    }
    /// Maps this layer to its registered `StyleId`.
    pub(crate) const fn style(self, styles: &EditorHighlightStyles) -> StyleId {
        match self {
            Self::WordOccurrence => styles.word_occurrence_bg,
            Self::FindAll => styles.find_all_bg,
            Self::FindActive => styles.find_active_bg,
            Self::BracketMatch => styles.bracket_match_bg,
            Self::Selection => styles.selection_bg,
            Self::HoverLink => styles.hover_link,
            Self::DiagnosticHint | Self::DiagnosticInfo | Self::DiagnosticWarning => {
                styles.diagnostic_warning
            }
            Self::DiagnosticError => styles.diagnostic_error,
        }
    }
}
/// One slice-local byte range tagged with its highlight priority layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawHighlightRange {
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub(crate) layer: HighlightLayer,
}
/// Per-frame highlight quota preventing any editor scope from exceeding `MAX_HIGHLIGHTS_PER_SCOPE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HighlightBudget {
    remaining: usize,
}
impl HighlightBudget {
    /// Creates a new per-frame budget capped to `kpui::MAX_HIGHLIGHTS_PER_SCOPE`.
    pub(crate) const fn new() -> Self {
        Self {
            remaining: MAX_HIGHLIGHTS_PER_SCOPE,
        }
    }
    /// Returns how many highlights may still be emitted this frame.
    pub(crate) const fn remaining(self) -> usize {
        self.remaining
    }
    /// Consumes `count` highlights from the budget, saturating at zero.
    pub(crate) fn consume(&mut self, count: usize) {
        self.remaining = self.remaining.saturating_sub(count);
    }
}
/// Inputs describing optional document-level highlights projected onto a single visible line slice.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LineOverlayRanges<'a> {
    pub(crate) selection: Option<(u64, u64)>,
    pub(crate) extra_selections: &'a [(u64, u64)],
    pub(crate) selection_focused: bool,
    pub(crate) word_occurrence: Option<&'a str>,
    pub(crate) max_word_hits: Option<usize>,
    pub(crate) find_matches: &'a [(u64, u64)],
    pub(crate) active_find: Option<(u64, u64)>,
    pub(crate) bracket_pair: Option<(u64, u64)>,
    pub(crate) hover_link: Option<(u64, u64)>,
    pub(crate) diagnostics: &'a [ProblemItemView],
    pub(crate) exact_squiggles: &'a [crate::workbench_app::lsp::sync::DiagnosticSquiggle],
    pub(crate) active_path: &'a str,
}
impl LineOverlayRanges<'_> {
    /// Returns highlight styles selecting active vs unfocused selection fill.
    const fn effective_styles(self, styles: &EditorHighlightStyles) -> EditorHighlightStyles {
        if self.selection_focused {
            *styles
        } else {
            EditorHighlightStyles {
                selection_bg: styles.selection_inactive_bg,
                ..*styles
            }
        }
    }
}
/// Composes deterministic, non-overlapping background bands and prioritized diagnostic decorations.
///
/// Every range edge is clamped and snapped onto valid UTF-8 grapheme cluster boundaries.
/// Syntax foreground colors (`TextPaintSpan`) are never altered by emitted highlights.
pub(crate) fn compose_line_highlights(
    text: &str,
    ranges: &[RawHighlightRange],
    styles: &EditorHighlightStyles,
    max_count: usize,
) -> Vec<TextHighlight> {
    let cap = max_count.min(MAX_HIGHLIGHTS_PER_SCOPE);
    if text.is_empty() || ranges.is_empty() || cap == 0 {
        return Vec::new();
    }
    let bounds = compute_grapheme_boundaries(text);
    let mut bg_ranges = Vec::new();
    let mut diag_ranges = Vec::new();
    for raw in ranges {
        let Some((start, end)) = snap_range_to_graphemes(raw.start_byte, raw.end_byte, &bounds)
        else {
            continue;
        };
        let snapped = RawHighlightRange {
            start_byte: start,
            end_byte: end,
            layer: raw.layer,
        };
        if raw.layer.is_background() {
            bg_ranges.push(snapped);
        } else {
            diag_ranges.push(snapped);
        }
    }
    let mut resolved = resolve_priority_partition(&bg_ranges);
    resolved.extend(resolve_priority_partition(&diag_ranges));
    // When tight on scope budget, retain the highest-priority segments first, then restore
    // deterministic `(kind, start_byte)` output order.
    if resolved.len() > cap {
        resolved.sort_by(|a, b| b.layer.cmp(&a.layer).then(a.start_byte.cmp(&b.start_byte)));
        resolved.truncate(cap);
    }
    resolved.sort_by(|a, b| {
        a.layer
            .is_background()
            .cmp(&b.layer.is_background())
            .reverse()
            .then(a.layer.cmp(&b.layer))
            .then(a.start_byte.cmp(&b.start_byte))
    });
    let mut out = Vec::with_capacity(resolved.len());
    for seg in resolved {
        let (Ok(start), Ok(end)) = (u32::try_from(seg.start_byte), u32::try_from(seg.end_byte))
        else {
            continue;
        };
        if let Ok(hl) =
            TextHighlight::new_checked(start, end, seg.layer.style(styles), seg.layer.kind())
        {
            out.push(hl);
        }
    }
    out
}
/// Projects document-level overlays and matching diagnostics onto one clipped line slice.
#[allow(
    clippy::too_many_lines,
    reason = "Linear overlay projection kept together so layer priority stays auditable"
)]
pub(crate) fn compute_slice_highlights(
    line: &EditorLineView,
    slice_text: &str,
    local_byte_start: usize,
    overlays: LineOverlayRanges<'_>,
    styles: &EditorHighlightStyles,
    budget: usize,
) -> Vec<TextHighlight> {
    if slice_text.is_empty() || budget == 0 {
        return Vec::new();
    }
    let doc_slice_start = line
        .slice_start_byte
        .saturating_add(local_byte_start as u64);
    let doc_slice_end = doc_slice_start.saturating_add(slice_text.len() as u64);
    let mut raw = Vec::new();
    if let Some(word) = overlays.word_occurrence {
        let word_cap = overlays.max_word_hits.unwrap_or(super::word_highlight::MAX_MATCHES_PER_LINE);
        for (start, end) in super::word_highlight::find_visible_identifier_occurrences_in_slice(
            slice_text, &line.spans, local_byte_start, word, word_cap,
        ) {
            raw.push(RawHighlightRange {
                start_byte: start,
                end_byte: end,
                layer: HighlightLayer::WordOccurrence,
            });
        }
    }
    for &(start, end) in overlays.find_matches {
        push_doc_range(
            &mut raw,
            start,
            end,
            doc_slice_start,
            doc_slice_end,
            HighlightLayer::FindAll,
        );
    }
    if let Some((start, end)) = overlays.active_find {
        push_doc_range(
            &mut raw,
            start,
            end,
            doc_slice_start,
            doc_slice_end,
            HighlightLayer::FindActive,
        );
    }
    if let Some((start, end)) = overlays.bracket_pair {
        push_bracket_range(
            &mut raw,
            start,
            end,
            doc_slice_start,
            doc_slice_end,
            slice_text,
        );
    }
    if let Some((start, end)) = overlays.hover_link {
        push_doc_range(
            &mut raw,
            start,
            end,
            doc_slice_start,
            doc_slice_end,
            HighlightLayer::HoverLink,
        );
    }
    if let Some((start, end)) = overlays.selection {
        push_doc_range(
            &mut raw,
            start,
            end,
            doc_slice_start,
            doc_slice_end,
            HighlightLayer::Selection,
        );
    }
    for &(start, end) in overlays.extra_selections {
        push_doc_range(
            &mut raw,
            start,
            end,
            doc_slice_start,
            doc_slice_end,
            HighlightLayer::Selection,
        );
    }
    if !overlays.exact_squiggles.is_empty() {
        raw.extend(diagnostics::exact_squiggle_ranges_for_slice(
            line, slice_text, local_byte_start, overlays.exact_squiggles,
        ));
    } else {
        for diag in overlays.diagnostics {
            if diag.line != line.number || !paths_match(&diag.path, overlays.active_path) { continue; }
            let layer = if diag.is_error { HighlightLayer::DiagnosticError } else { HighlightLayer::DiagnosticWarning };
            if let Some((start, end)) = diagnostic_span_in_slice(slice_text, diag.column) {
                raw.push(RawHighlightRange { start_byte: start, end_byte: end, layer });
            }
        }
    }
    let effective_styles = overlays.effective_styles(styles);
    compose_line_highlights(slice_text, &raw, &effective_styles, budget)
}
/// Splits already-composed highlights cleanly across a caret byte offset.
#[cfg(test)]
pub(crate) fn split_highlights_at(
    highlights: &[TextHighlight],
    split_byte: usize,
) -> (Vec<TextHighlight>, Vec<TextHighlight>) {
    let split = u32::try_from(split_byte).unwrap_or(u32::MAX);
    let mut prefix = Vec::new();
    let mut suffix = Vec::new();
    for &hl in highlights {
        let s = hl.start_byte();
        let e = hl.end_byte();
        if e <= split {
            prefix.push(hl);
        } else if s >= split {
            if let Ok(shifted) =
                TextHighlight::new_checked(s - split, e - split, hl.style(), hl.kind())
            {
                suffix.push(shifted);
            }
        } else {
            if let Ok(left) = TextHighlight::new_checked(s, split, hl.style(), hl.kind()) {
                prefix.push(left);
            }
            if let Ok(right) = TextHighlight::new_checked(0, e - split, hl.style(), hl.kind()) {
                suffix.push(right);
            }
        }
    }
    (prefix, suffix)
}
/// Clips a document-absolute byte range into `[doc_slice_start, doc_slice_end)`.
fn push_doc_range(
    out: &mut Vec<RawHighlightRange>,
    start: u64,
    end: u64,
    doc_slice_start: u64,
    doc_slice_end: u64,
    layer: HighlightLayer,
) {
    if end <= doc_slice_start || start >= doc_slice_end || start >= end {
        return;
    }
    let clipped_start = start.max(doc_slice_start).saturating_sub(doc_slice_start);
    let clipped_end = end.min(doc_slice_end).saturating_sub(doc_slice_start);
    if let (Ok(s), Ok(e)) = (usize::try_from(clipped_start), usize::try_from(clipped_end))
        && s < e
    {
        out.push(RawHighlightRange {
            start_byte: s,
            end_byte: e,
            layer,
        });
    }
}
/// Highlights the single open and close bracket glyphs when present in this slice.
fn push_bracket_range(
    out: &mut Vec<RawHighlightRange>,
    open_byte: u64,
    close_byte: u64,
    doc_slice_start: u64,
    doc_slice_end: u64,
    slice_text: &str,
) {
    for &byte in &[open_byte, close_byte] {
        if byte < doc_slice_start || byte >= doc_slice_end {
            continue;
        }
        let local = (byte - doc_slice_start) as usize;
        if let Some(ch) = slice_text.get(local..).and_then(|s| s.chars().next()) {
            out.push(RawHighlightRange {
                start_byte: local,
                end_byte: local.saturating_add(ch.len_utf8()),
                layer: HighlightLayer::BracketMatch,
            });
        }
    }
}
/// Partitions overlapping ranges so the highest `HighlightLayer` owns each elementary interval.
fn resolve_priority_partition(ranges: &[RawHighlightRange]) -> Vec<RawHighlightRange> {
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut points = Vec::with_capacity(ranges.len().saturating_mul(2));
    for r in ranges {
        points.push(r.start_byte);
        points.push(r.end_byte);
    }
    points.sort_unstable();
    points.dedup();
    let mut out: Vec<RawHighlightRange> = Vec::new();
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a >= b {
            continue;
        }
        let winner = ranges
            .iter()
            .filter(|r| r.start_byte <= a && r.end_byte >= b)
            .map(|r| r.layer)
            .max();
        let Some(layer) = winner else {
            continue;
        };
        if let Some(last) = out.last_mut()
            && last.layer == layer
            && last.end_byte == a
        {
            last.end_byte = b;
        } else {
            out.push(RawHighlightRange {
                start_byte: a,
                end_byte: b,
                layer,
            });
        }
    }
    out
}
/// Snaps `(start, end)` to valid grapheme boundaries, dropping ranges that collapse to empty.
fn snap_range_to_graphemes(start: usize, end: usize, bounds: &[usize]) -> Option<(usize, usize)> {
    if start >= end || bounds.len() < 2 {
        return None;
    }
    let max_byte = *bounds.last()?;
    let clamped_start = start.min(max_byte);
    let clamped_end = end.min(max_byte);
    if clamped_start >= clamped_end {
        return None;
    }
    // Snap start down and end up to whole grapheme clusters so glyphs are never split visually.
    let s_idx = bounds
        .partition_point(|&b| b <= clamped_start)
        .saturating_sub(1);
    let e_idx = bounds.partition_point(|&b| b < clamped_end);
    let snapped_start = bounds[s_idx];
    let snapped_end = bounds.get(e_idx).copied().unwrap_or(max_byte);
    (snapped_start < snapped_end).then_some((snapped_start, snapped_end))
}
/// Computes a slice-local diagnostic span anchored at a 1-based column.
fn diagnostic_span_in_slice(slice_text: &str, col_1based: u64) -> Option<(usize, usize)> {
    let trimmed = slice_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let target_char = col_1based.saturating_sub(1) as usize;
    let anchor = slice_text
        .char_indices()
        .nth(target_char)
        .map(|(idx, _)| idx)
        .unwrap_or_else(|| slice_text.len() - slice_text.trim_start().len());
    // Cover full quoted literals (e.g. `"type_err"`) instead of stopping at the opening quote.
    if let Some(quote @ ('"' | '\'')) = slice_text.get(anchor..).and_then(|s| s.chars().next()) {
        let rest = &slice_text[anchor + quote.len_utf8()..];
        if let Some(rel_end) = rest.find(quote) {
            return Some((
                anchor,
                anchor + quote.len_utf8() + rel_end + quote.len_utf8(),
            ));
        }
    }
    let (start, end) = kode_editor::editing_helpers::word_bounds_at(slice_text, anchor);
    if start < end {
        Some((start, end))
    } else {
        let lead = slice_text.len() - slice_text.trim_start().len();
        let ch = slice_text.get(lead..)?.chars().next()?;
        Some((lead, lead + ch.len_utf8()))
    }
}
/// Compares diagnostic and active tab paths after normalizing Windows backslashes.
///
/// When `diag_path` carries only a basename (as projected by `lsp::sync::problem_items`),
/// match against the active tab's basename so files under `src/` still receive squiggles.
fn paths_match(diag_path: &str, active_path: &str) -> bool {
    if diag_path.is_empty() || active_path.is_empty() {
        return false;
    }
    if diag_path == active_path {
        return true;
    }
    let diag_norm = diag_path.replace('\\', "/");
    let active_norm = active_path.replace('\\', "/");
    if diag_norm.eq_ignore_ascii_case(&active_norm) {
        return true;
    }
    if !diag_norm.contains('/') {
        let active_base = active_norm.rsplit('/').next().unwrap_or(&active_norm);
        return diag_norm.eq_ignore_ascii_case(active_base);
    }
    false
}
#[cfg(test)]
mod tests;
