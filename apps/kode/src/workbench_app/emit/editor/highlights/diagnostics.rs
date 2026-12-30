// @author kongweiguang
#![deny(unsafe_code)]

//! Exact diagnostic squiggle/underline projection and gutter dot helpers from `DiagnosticsFanoutSnapshot`.

use crate::workbench_app::lsp::sync::{
    DiagnosticSeverityKind, DiagnosticSquiggle, DiagnosticsFanoutSnapshot,
};
use crate::workbench_app::model::EditorLineView;
#[cfg(test)]
use kpui::prelude::{StyleId, TextHighlight, TextHighlightKind};
#[cfg(test)]
use kpui::types::text_span::compute_grapheme_boundaries;

#[cfg(test)]
use super::super::highlight_styles::EditorHighlightStyles;
use super::{HighlightLayer, RawHighlightRange};
#[cfg(test)]
use super::snap_range_to_graphemes;

/// Maps a normalized diagnostic severity to its highlight priority layer.
#[must_use]
pub(crate) const fn layer_for_severity(sev: DiagnosticSeverityKind) -> HighlightLayer {
    match sev {
        DiagnosticSeverityKind::Error => HighlightLayer::DiagnosticError,
        DiagnosticSeverityKind::Warning => HighlightLayer::DiagnosticWarning,
        DiagnosticSeverityKind::Info => HighlightLayer::DiagnosticInfo,
        DiagnosticSeverityKind::Hint => HighlightLayer::DiagnosticHint,
    }
}

/// Returns the gutter dot severity for 1-based `line` from an atomic `DiagnosticsFanoutSnapshot`.
#[must_use]
pub(crate) fn gutter_dot_for_line(
    fanout: &DiagnosticsFanoutSnapshot,
    line_1based: u64,
) -> Option<DiagnosticSeverityKind> {
    fanout.gutter_dots.get(&line_1based).copied()
}

/// Projects exact UTF-8 byte `start_col..end_col` diagnostic squiggles onto one visible slice.
///
/// `kode_lsp::Diagnostic` columns and `local_byte_start` are both UTF-8 byte offsets. Out-of-slice
/// diagnostics (including those scrolled past to the left) are skipped cleanly instead of clamping
/// onto column 0. Honors all four LSP severity tiers (`Error`, `Warning`, `Info`, `Hint`).
#[must_use]
pub(crate) fn exact_squiggle_ranges_for_slice(
    line: &EditorLineView,
    slice_text: &str,
    local_byte_start: usize,
    squiggles: &[DiagnosticSquiggle],
) -> Vec<RawHighlightRange> {
    if slice_text.is_empty() || squiggles.is_empty() {
        return Vec::new();
    }
    let slice_len = slice_text.len();
    let slice_end = local_byte_start.saturating_add(slice_len);
    let mut out = Vec::new();
    for sq in squiggles {
        if sq.line != line.number {
            continue;
        }
        let col_start = sq.start_col as usize;
        let col_end = sq.end_col.max(sq.start_col.saturating_add(1)) as usize;
        if col_end <= local_byte_start || col_start >= slice_end {
            continue;
        }
        let raw_s = col_start.saturating_sub(local_byte_start).min(slice_len);
        let raw_e = col_end.saturating_sub(local_byte_start).min(slice_len);
        let s = floor_char_boundary(slice_text, raw_s);
        let mut e = ceil_char_boundary(slice_text, raw_e);
        if e <= s {
            e = slice_text[s..]
                .chars()
                .next()
                .map_or(s, |ch| s + ch.len_utf8());
        }
        if s < e {
            out.push(RawHighlightRange {
                start_byte: s,
                end_byte: e,
                layer: layer_for_severity(sq.severity),
            });
        }
    }
    out
}

/// Converts exact `DiagnosticSquiggle` spans directly into KPUI `TextHighlight` decorations.
#[cfg(test)]
#[must_use]
pub(crate) fn build_exact_diagnostic_highlights(
    line: &EditorLineView,
    slice_text: &str,
    local_byte_start: usize,
    squiggles: &[DiagnosticSquiggle],
    styles: &EditorHighlightStyles,
    max_count: usize,
) -> Vec<TextHighlight> {
    let raw = exact_squiggle_ranges_for_slice(line, slice_text, local_byte_start, squiggles);
    if raw.is_empty() || max_count == 0 {
        return Vec::new();
    }
    let bounds = compute_grapheme_boundaries(slice_text);
    let mut out = Vec::with_capacity(raw.len().min(max_count));
    for r in raw.into_iter().take(max_count) {
        if let Some((start, end)) = snap_range_to_graphemes(r.start_byte, r.end_byte, &bounds)
            && let (Ok(s), Ok(e)) = (u32::try_from(start), u32::try_from(end))
            && let Ok(hl) = TextHighlight::new_checked(
                s,
                e,
                style_for_layer(r.layer, styles),
                kind_for_layer(r.layer),
            )
        {
            out.push(hl);
        }
    }
    out
}

#[cfg(test)]
const fn kind_for_layer(layer: HighlightLayer) -> TextHighlightKind {
    match layer {
        HighlightLayer::DiagnosticError => TextHighlightKind::Squiggle,
        HighlightLayer::DiagnosticWarning
        | HighlightLayer::DiagnosticInfo
        | HighlightLayer::DiagnosticHint => TextHighlightKind::Underline,
        _ => TextHighlightKind::Background,
    }
}

#[cfg(test)]
const fn style_for_layer(layer: HighlightLayer, styles: &EditorHighlightStyles) -> StyleId {
    match layer {
        HighlightLayer::DiagnosticError => styles.diagnostic_error,
        HighlightLayer::DiagnosticWarning
        | HighlightLayer::DiagnosticInfo
        | HighlightLayer::DiagnosticHint => styles.diagnostic_warning,
        _ => styles.word_occurrence_bg,
    }
}

/// Walks down to the nearest valid UTF-8 scalar boundary at or before `byte`.
fn floor_char_boundary(text: &str, byte: usize) -> usize {
    let mut idx = byte.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Walks up to the nearest valid UTF-8 scalar boundary at or after `byte`.
fn ceil_char_boundary(text: &str, byte: usize) -> usize {
    let mut idx = byte.min(text.len());
    while idx < text.len() && !text.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_styles() -> EditorHighlightStyles {
        EditorHighlightStyles {
            word_occurrence_bg: StyleId(1),
            find_all_bg: StyleId(2),
            find_active_bg: StyleId(3),
            bracket_match_bg: StyleId(4),
            selection_bg: StyleId(5),
            selection_inactive_bg: StyleId(6),
            diagnostic_error: StyleId(7),
            diagnostic_warning: StyleId(8),
            hover_link: StyleId(9),
            git_added_bar: StyleId(10),
            git_modified_bar: StyleId(11),
            git_deleted_bar: StyleId(12),
            inlay_hint_row: StyleId(13),
            inlay_hint_pill: StyleId(14),
            inlay_hint_text: StyleId(15),
            inlay_hint_gap: StyleId(16),
            line_num_col: StyleId(17),
            fold_pill: StyleId(18),
            fold_pill_text: StyleId(19),
        }
    }

    #[test]
    fn exact_squiggles_cover_start_to_end_and_all_four_severity_tiers() {
        let mut fanout = DiagnosticsFanoutSnapshot::default();
        fanout.gutter_dots.insert(4, DiagnosticSeverityKind::Error);
        fanout.gutter_dots.insert(5, DiagnosticSeverityKind::Warning);
        assert_eq!(gutter_dot_for_line(&fanout, 4), Some(DiagnosticSeverityKind::Error));
        assert_eq!(gutter_dot_for_line(&fanout, 5), Some(DiagnosticSeverityKind::Warning));
        assert_eq!(gutter_dot_for_line(&fanout, 6), None);
        assert_eq!(layer_for_severity(DiagnosticSeverityKind::Info), HighlightLayer::DiagnosticInfo);
        assert_eq!(layer_for_severity(DiagnosticSeverityKind::Hint), HighlightLayer::DiagnosticHint);

        let line = EditorLineView {
            number: 4,
            text: "    let value: i32 = wrong_expr;".to_owned(),
            slice_start_byte: 0,
            slice_start_col: 0,
            slice_applied: false,
            spans: Vec::new(),
            cursor_in_slice: None,
        };
        let squiggles = [DiagnosticSquiggle {
            line: 4,
            start_col: 21,
            end_col: 31,
            severity: DiagnosticSeverityKind::Error,
        }];
        let highlights =
            build_exact_diagnostic_highlights(&line, &line.text, 0, &squiggles, &dummy_styles(), 16);
        assert_eq!(highlights.len(), 1);
        assert_eq!(highlights[0].kind(), TextHighlightKind::Squiggle);
        assert_eq!((highlights[0].start_byte(), highlights[0].end_byte()), (21, 31));
    }

    #[test]
    fn exact_squiggles_use_utf8_bytes_with_cjk_prefix_and_skip_scrolled_past_spans() {
        let text = "let s = \"你好\"; bad_sym();";
        let bad_start = text.find("bad_sym").unwrap_or(0);
        let bad_end = bad_start + "bad_sym".len();
        let line = EditorLineView {
            number: 1,
            text: text.to_owned(),
            slice_start_byte: 0,
            slice_start_col: 0,
            slice_applied: false,
            spans: Vec::new(),
            cursor_in_slice: None,
        };
        let squiggles = [DiagnosticSquiggle {
            line: 1,
            start_col: bad_start as u64,
            end_col: bad_end as u64,
            severity: DiagnosticSeverityKind::Error,
        }];
        let highlights =
            build_exact_diagnostic_highlights(&line, text, 0, &squiggles, &dummy_styles(), 16);
        assert_eq!(highlights.len(), 1);
        assert_eq!(
            (highlights[0].start_byte() as usize, highlights[0].end_byte() as usize),
            (bad_start, bad_end)
        );

        // Diagnostic completely left of horizontal scroll must emit zero ghost squiggles.
        let scrolled_slice = &text[bad_end..];
        let ghost = build_exact_diagnostic_highlights(
            &line,
            scrolled_slice,
            bad_end,
            &squiggles,
            &dummy_styles(),
            16,
        );
        assert!(ghost.is_empty(), "expected no ghost col-0 squiggle, got {ghost:?}");
    }
}
