// @author kongweiguang

//! Unit tests for multi-layer `TextHighlight` priority, UTF-8/emoji/CJK snapping, and caps.

use super::*;
use crate::workbench_app::model::{SyntaxKind, SyntaxSpanView};
use kpui::prelude::validate_text_paint_spans;

fn dummy_styles() -> EditorHighlightStyles {
    EditorHighlightStyles {
        word_occurrence_bg: StyleId(9),
        find_all_bg: StyleId(10),
        find_active_bg: StyleId(11),
        bracket_match_bg: StyleId(12),
        selection_bg: StyleId(13),
        selection_inactive_bg: StyleId(19),
        diagnostic_error: StyleId(14),
        diagnostic_warning: StyleId(15),
        hover_link: StyleId(20),
        git_added_bar: StyleId(16),
        git_modified_bar: StyleId(17),
        git_deleted_bar: StyleId(18),
        inlay_hint_row: StyleId(21),
        inlay_hint_pill: StyleId(22),
        inlay_hint_text: StyleId(23),
        inlay_hint_gap: StyleId(24),
        line_num_col: StyleId(25),
        fold_pill: StyleId(26),
        fold_pill_text: StyleId(27),
    }
}

/// The hovered identifier is underlined in the accent color, including over diagnostics.
#[test]
fn hover_link_underlines_the_symbol_and_clears_with_its_range() {
    let line = EditorLineView {
        number: 1,
        text: "fn target() {}".to_owned(),
        slice_start_byte: 0,
        slice_start_col: 0,
        slice_applied: false,
        spans: Vec::new(),
        cursor_in_slice: None,
    };
    let styles = dummy_styles();
    let overlays = LineOverlayRanges { hover_link: Some((3, 9)), ..LineOverlayRanges::default() };
    let highlights = compute_slice_highlights(&line, &line.text, 0, overlays, &styles, 64);
    assert!(highlights.iter().any(|h| h.kind() == TextHighlightKind::Underline
        && h.style() == styles.hover_link && h.start_byte() == 3 && h.end_byte() == 9));
    let overlap = compose_line_highlights(&line.text, &[
        RawHighlightRange { start_byte: 3, end_byte: 9, layer: HighlightLayer::DiagnosticError },
        RawHighlightRange { start_byte: 3, end_byte: 9, layer: HighlightLayer::HoverLink },
    ], &styles, 64);
    assert!(overlap.iter().any(|h| h.kind() == TextHighlightKind::Underline && h.style() == styles.hover_link));
    let cleared = compute_slice_highlights(&line, &line.text, 0, LineOverlayRanges::default(), &styles, 64);
    assert!(cleared.is_empty());
}

#[test]
fn hover_link_tint_splits_syntax_spans_without_overlap() {
    use super::super::helpers::with_hover_link_tint;
    let spans = [
        SyntaxSpanView { start_byte: 0, end_byte: 2, kind: SyntaxKind::Keyword },
        SyntaxSpanView { start_byte: 3, end_byte: 12, kind: SyntaxKind::Function },
    ];
    let tinted = with_hover_link_tint(&spans, 15, Some((5, 9)))
        .unwrap_or_else(|| panic!("expected tinted spans"));
    assert_eq!(
        tinted,
        vec![
            SyntaxSpanView { start_byte: 0, end_byte: 2, kind: SyntaxKind::Keyword },
            SyntaxSpanView { start_byte: 3, end_byte: 5, kind: SyntaxKind::Function },
            SyntaxSpanView { start_byte: 5, end_byte: 9, kind: SyntaxKind::Attribute },
            SyntaxSpanView { start_byte: 9, end_byte: 12, kind: SyntaxKind::Function },
        ]
    );
    assert!(with_hover_link_tint(&spans, 15, None).is_none());
    let from_empty = with_hover_link_tint(&[], 10, Some((2, 6)))
        .unwrap_or_else(|| panic!("expected empty tint"));
    assert_eq!(from_empty, vec![SyntaxSpanView { start_byte: 2, end_byte: 6, kind: SyntaxKind::Attribute }]);
}

#[test]
fn diagnostic_basename_matches_subdir_path_and_emits_error_squiggle() {
    assert!(paths_match("lib.rs", "src/lib.rs"));
    assert!(paths_match("lib.rs", r"C:\demo\src\lib.rs"));
    assert!(!paths_match("tests/lib.rs", "src/lib.rs"));
    assert!(!paths_match("main.rs", "src/lib.rs"));

    let line = EditorLineView {
        number: 9,
        text: "    let bad: i32 = \"type_err\";".to_owned(),
        slice_start_byte: 0,
        slice_start_col: 0,
        slice_applied: false,
        spans: Vec::new(),
        cursor_in_slice: None,
    };
    let diags = [ProblemItemView {
        path: "lib.rs".to_owned(),
        line: 9,
        column: 20,
        is_error: true,
        severity: crate::workbench_app::lsp::sync::DiagnosticSeverityKind::Error,
        message: "mismatched types".to_owned(),
        source: None,
        code: None,
    }];
    let styles = dummy_styles();
    let out = compute_slice_highlights(
        &line,
        &line.text,
        0,
        LineOverlayRanges {
            diagnostics: &diags,
            active_path: "src/lib.rs",
            ..LineOverlayRanges::default()
        },
        &styles,
        64,
    );
    assert!(
        out.iter().any(|h| h.kind() == TextHighlightKind::Squiggle
            && h.style() == styles.diagnostic_error
            && (h.end_byte() - h.start_byte()) as usize == "\"type_err\"".len()),
        "expected full red error squiggle under \"type_err\", got {out:?}"
    );
}

#[test]
fn priority_order_splits_overlaps_deterministically() {
    let text = "abcdefghij";
    let styles = dummy_styles();
    let ranges = [
        RawHighlightRange {
            start_byte: 0,
            end_byte: 10,
            layer: HighlightLayer::FindAll,
        },
        RawHighlightRange {
            start_byte: 2,
            end_byte: 8,
            layer: HighlightLayer::FindActive,
        },
        RawHighlightRange {
            start_byte: 3,
            end_byte: 7,
            layer: HighlightLayer::BracketMatch,
        },
        RawHighlightRange {
            start_byte: 4,
            end_byte: 6,
            layer: HighlightLayer::Selection,
        },
        RawHighlightRange {
            start_byte: 1,
            end_byte: 9,
            layer: HighlightLayer::DiagnosticWarning,
        },
        RawHighlightRange {
            start_byte: 4,
            end_byte: 6,
            layer: HighlightLayer::DiagnosticError,
        },
    ];
    let composed = compose_line_highlights(text, &ranges, &styles, 64);

    // Background bands must partition cleanly without overlap and obey FindAll < FindActive < Bracket < Selection.
    let bg: Vec<_> = composed
        .iter()
        .filter(|h| h.kind() == TextHighlightKind::Background)
        .map(|h| (h.start_byte(), h.end_byte(), h.style()))
        .collect();
    assert_eq!(
        bg,
        vec![
            (0, 2, StyleId(10)),
            (8, 10, StyleId(10)),
            (2, 3, StyleId(11)),
            (7, 8, StyleId(11)),
            (3, 4, StyleId(12)),
            (6, 7, StyleId(12)),
            (4, 6, StyleId(13)),
        ]
    );

    // Diagnostics overlay independently: Error squiggle overrides Warning underline on 4..6.
    let warnings: Vec<_> = composed
        .iter()
        .filter(|h| h.kind() == TextHighlightKind::Underline)
        .map(|h| (h.start_byte(), h.end_byte()))
        .collect();
    assert_eq!(warnings, vec![(1, 4), (6, 9)]);
    let errors: Vec<_> = composed
        .iter()
        .filter(|h| h.kind() == TextHighlightKind::Squiggle)
        .map(|h| (h.start_byte(), h.end_byte()))
        .collect();
    assert_eq!(errors, vec![(4, 6)]);
}

#[test]
fn utf8_cjk_and_zwj_emoji_snap_to_grapheme_boundaries_and_preserve_syntax_fg() {
    let text = "let s = \"中👨‍👩‍👧‍👦文\";";
    let styles = dummy_styles();
    let emoji_start = text.find("👨‍👩‍👧‍👦").unwrap_or(0);
    let emoji_end = emoji_start + "👨‍👩‍👧‍👦".len();
    let mid_emoji = emoji_start + 3; // inside multi-scalar ZWJ cluster

    let composed = compose_line_highlights(
        text,
        &[
            RawHighlightRange {
                start_byte: mid_emoji,
                end_byte: mid_emoji + 2,
                layer: HighlightLayer::Selection,
            },
            RawHighlightRange {
                start_byte: emoji_start,
                end_byte: emoji_end,
                layer: HighlightLayer::DiagnosticError,
            },
        ],
        &styles,
        32,
    );
    assert_eq!(composed.len(), 2);
    for hl in &composed {
        assert_eq!(hl.start_byte() as usize, emoji_start);
        assert_eq!(hl.end_byte() as usize, emoji_end);
        assert!(text.is_char_boundary(hl.start_byte() as usize));
        assert!(text.is_char_boundary(hl.end_byte() as usize));
    }

    // Verify syntax paint spans stay 100% intact independently of highlights.
    let kw_span = SyntaxSpanView {
        start_byte: 0,
        end_byte: 3,
        kind: SyntaxKind::Keyword,
    };
    let bounds = compute_grapheme_boundaries(text);
    let paint = [kpui::prelude::TextPaintSpan::new(
        kw_span.start_byte,
        kw_span.end_byte,
        StyleId(99),
    )];
    assert!(validate_text_paint_spans(text, &paint, &bounds).is_ok());
}

#[test]
fn budget_cap_retains_highest_priority_and_respects_scope_limit() {
    let text: String = "a".repeat(200);
    let styles = dummy_styles();
    let mut ranges = Vec::new();
    for i in 0..50 {
        ranges.push(RawHighlightRange {
            start_byte: i * 2,
            end_byte: i * 2 + 1,
            layer: HighlightLayer::FindAll,
        });
    }
    ranges.push(RawHighlightRange {
        start_byte: 150,
        end_byte: 155,
        layer: HighlightLayer::DiagnosticError,
    });
    ranges.push(RawHighlightRange {
        start_byte: 160,
        end_byte: 165,
        layer: HighlightLayer::Selection,
    });

    let capped = compose_line_highlights(&text, &ranges, &styles, 5);
    assert_eq!(capped.len(), 5);
    assert!(
        capped
            .iter()
            .any(|h| h.kind() == TextHighlightKind::Squiggle)
    );
    assert!(capped.iter().any(|h| h.style() == styles.selection_bg));

    let mut budget = HighlightBudget::new();
    assert_eq!(budget.remaining(), MAX_HIGHLIGHTS_PER_SCOPE);
    budget.consume(MAX_HIGHLIGHTS_PER_SCOPE + 10);
    assert_eq!(budget.remaining(), 0);
}

#[test]
fn split_highlights_at_partitions_straddling_ranges() {
    let styles = dummy_styles();
    let h1 = TextHighlight::new_checked(0, 10, styles.selection_bg, TextHighlightKind::Background)
        .unwrap_or_else(|e| panic!("unexpected error: {e}"));
    let h2 =
        TextHighlight::new_checked(4, 12, styles.diagnostic_error, TextHighlightKind::Squiggle)
            .unwrap_or_else(|e| panic!("unexpected error: {e}"));
    let (prefix, suffix) = split_highlights_at(&[h1, h2], 6);
    assert_eq!(prefix.len(), 2);
    assert_eq!(prefix[0].start_byte(), 0);
    assert_eq!(prefix[0].end_byte(), 6);
    assert_eq!(prefix[1].start_byte(), 4);
    assert_eq!(prefix[1].end_byte(), 6);
    assert_eq!(suffix.len(), 2);
    assert_eq!(suffix[0].start_byte(), 0);
    assert_eq!(suffix[0].end_byte(), 4);
    assert_eq!(suffix[1].start_byte(), 0);
    assert_eq!(suffix[1].end_byte(), 6);
}

#[test]
fn selection_focus_switches_between_active_and_inactive_styles() {
    let styles = dummy_styles();
    let line = EditorLineView {
        number: 1,
        text: "let application = application;".to_string(),
        spans: Vec::new(),
        slice_start_byte: 0,
        slice_start_col: 0,
        cursor_in_slice: Some(4),
        slice_applied: false,
    };
    let focused = compute_slice_highlights(
        &line,
        &line.text,
        0,
        LineOverlayRanges {
            selection: Some((4, 15)),
            extra_selections: &[(18, 29)],
            selection_focused: true,
            word_occurrence: Some("application"),
            ..LineOverlayRanges::default()
        },
        &styles,
        64,
    );
    assert!(focused.iter().any(|h| h.start_byte() == 4 && h.end_byte() == 15 && h.style() == styles.selection_bg));
    assert!(focused.iter().any(|h| h.start_byte() == 18 && h.end_byte() == 29 && h.style() == styles.selection_bg));

    let unfocused = compute_slice_highlights(
        &line,
        &line.text,
        0,
        LineOverlayRanges {
            selection: Some((4, 15)),
            selection_focused: false,
            word_occurrence: Some("application"),
            ..LineOverlayRanges::default()
        },
        &styles,
        64,
    );
    assert!(unfocused.iter().any(|h| h.start_byte() == 4 && h.end_byte() == 15 && h.style() == styles.selection_inactive_bg));
    assert!(unfocused.iter().any(|h| h.start_byte() == 18 && h.end_byte() == 29 && h.style() == styles.word_occurrence_bg));
    assert!(!unfocused.iter().any(|h| h.style() == styles.selection_bg));
}

#[test]
fn all_eight_themes_provide_visible_selection_inactive_and_occurrence_colors() {
    let rgb_dist = |a: kpui::types::Color, b: kpui::types::Color| -> f32 {
        let [ar, ag, ab, _] = a.to_rgba8_premul();
        let [br, bg, bb, _] = b.to_rgba8_premul();
        let dr = f32::from(ar) - f32::from(br);
        let dg = f32::from(ag) - f32::from(bg);
        let db = f32::from(ab) - f32::from(bb);
        (dr * dr + dg * dg + db * db).sqrt()
    };
    for preset in crate::theme::KodeThemeId::ALL {
        let colors = crate::workbench_app::theme::theme_colors_for_preset(preset);
        let (sel, sel_i, occ) =
            super::super::highlight_styles::selection_palette_for(colors, preset.is_dark());
        let occ_comp = kpui::kit::composite_over(occ, colors.card);
        assert!(
            rgb_dist(sel, colors.card) >= 95.0,
            "{preset:?}: focused selection too close to card"
        );
        assert!(
            rgb_dist(sel_i, colors.card) >= 55.0,
            "{preset:?}: inactive selection too close to card"
        );
        assert!(
            rgb_dist(occ_comp, colors.card) >= 16.0,
            "{preset:?}: word occurrence too close to card ({})",
            rgb_dist(occ_comp, colors.card)
        );
        assert!(
            rgb_dist(occ_comp, colors.card) < rgb_dist(sel_i, colors.card),
            "{preset:?}: word occurrence should stay softer than inactive selection"
        );
        assert!(
            rgb_dist(sel, sel_i) >= 30.0,
            "{preset:?}: focused and inactive selection indistinguishable"
        );
        if matches!(
            preset,
            crate::theme::KodeThemeId::KodeDark
                | crate::theme::KodeThemeId::IdeaDark
                | crate::theme::KodeThemeId::FleetDark
                | crate::theme::KodeThemeId::ClaudeDark
                | crate::theme::KodeThemeId::ObsidianDark
        ) {
            assert!(
                kpui::kit::contrast_ratio(sel, colors.card) >= 3.0,
                "{preset:?}: focused selection contrast vs card below 3.0:1"
            );
        }
        assert!(
            kpui::kit::contrast_ratio(colors.text_body, sel) >= 3.4,
            "{preset:?}: text readability over focused selection below 3.4:1"
        );
    }
}

#[test]
fn compute_slice_highlights_respects_viewport_word_hit_cap() {
    let styles = dummy_styles();
    let line = EditorLineView {
        number: 1,
        text: "foo foo foo foo foo".to_string(),
        spans: Vec::new(),
        cursor_in_slice: Some(0),
        slice_start_byte: 0,
        slice_start_col: 0,
        slice_applied: false,
    };
    let capped = compute_slice_highlights(
        &line,
        &line.text,
        0,
        LineOverlayRanges {
            word_occurrence: Some("foo"),
            max_word_hits: Some(2),
            ..LineOverlayRanges::default()
        },
        &styles,
        64,
    );
    assert_eq!(
        capped.iter().filter(|h| h.style() == styles.word_occurrence_bg).count(),
        2
    );
    let zero = compute_slice_highlights(
        &line,
        &line.text,
        0,
        LineOverlayRanges {
            word_occurrence: Some("foo"),
            max_word_hits: Some(0),
            ..LineOverlayRanges::default()
        },
        &styles,
        64,
    );
    assert!(zero.iter().all(|h| h.style() != styles.word_occurrence_bg));
}
