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
        diagnostic_error: StyleId(14),
        diagnostic_warning: StyleId(15),
        git_added_bar: StyleId(16),
        git_modified_bar: StyleId(17),
        git_deleted_bar: StyleId(18),
    }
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
