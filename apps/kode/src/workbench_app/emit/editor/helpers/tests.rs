// @author kongweiguang

//! Unit tests for caret splitting, unicode wrapping, and span validation helpers.

use super::*;
use crate::workbench_app::model::SyntaxKind;
use kpui::prelude::StyleId;

fn dummy_styles() -> SyntaxStyles {
    let s = StyleId(1);
    SyntaxStyles {
        body: s,
        comment: StyleId(2),
        comment_normal: StyleId(11),
        comment_selected: StyleId(12),
        comment_selected_normal: StyleId(13),
        keyword: StyleId(3),
        type_: StyleId(4),
        function: StyleId(5),
        string: StyleId(6),
        number: StyleId(7),
        attribute: StyleId(8),
        tag: StyleId(9),
        markdown_code: StyleId(10),
        markdown_link: StyleId(14),
    }
}

#[test]
fn caret_split_preserves_syntax_spans_across_straddling_token() {
    let text = "let 中文 = \"hi\";";
    let kw_end = "let".len() as u32;
    let str_start = text.find("\"hi\"").unwrap_or(0) as u32;
    let str_end = str_start + "\"hi\"".len() as u32;
    let spans = vec![
        SyntaxSpanView {
            start_byte: 0,
            end_byte: kw_end,
            kind: SyntaxKind::Keyword,
        },
        SyntaxSpanView {
            start_byte: str_start,
            end_byte: str_end,
            kind: SyntaxKind::String,
        },
    ];
    let split = caret_split_window(text, &spans, 1);
    assert_eq!(split.prefix, "l");
    assert_eq!(split.suffix, "et 中文 = \"hi\";");
    assert_eq!(
        split.prefix_spans,
        vec![SyntaxSpanView {
            start_byte: 0,
            end_byte: 1,
            kind: SyntaxKind::Keyword
        }]
    );
    assert_eq!(split.suffix_spans.len(), 2);
    assert_eq!(split.suffix_spans[0].start_byte, 0);
    assert_eq!(split.suffix_spans[0].end_byte, 2);
    assert_eq!(split.suffix_spans[0].kind, SyntaxKind::Keyword);
    assert_eq!(split.suffix_spans[1].kind, SyntaxKind::String);

    let styles = dummy_styles();
    assert!(paint_spans(split.prefix, &split.prefix_spans, &styles).is_some());
    assert!(paint_spans(split.suffix, &split.suffix_spans, &styles).is_some());
}

#[test]
fn caret_split_snaps_mid_cjk_and_emoji_to_grapheme_boundary() {
    let text = "a👨‍👩‍👧‍👦中b";
    let mid_emoji = 3;
    let split = caret_split_window(text, &[], mid_emoji);
    assert_eq!(split.prefix, "a");
    assert_eq!(split.suffix, "👨‍👩‍👧‍👦中b");

    let end = caret_split_window(text, &[], text.len() + 10);
    assert_eq!(end.prefix, text);
    assert_eq!(end.suffix, "");

    let empty = caret_split_window("", &[], 0);
    assert_eq!(empty.prefix, "");
    assert_eq!(empty.suffix, "");
}

#[test]
fn wrap_line_window_wraps_long_unicode_lines_and_remaps_spans() {
    let text = "fn 你好世界() {}";
    let fn_end = "fn".len() as u32;
    let spans = vec![SyntaxSpanView {
        start_byte: 0,
        end_byte: fn_end,
        kind: SyntaxKind::Keyword,
    }];
    let wrapped = wrap_line_window(text, &spans, 4);
    assert!(wrapped.len() >= 3);
    let joined: String = wrapped.iter().map(|(s, _)| *s).collect();
    assert_eq!(joined, text);
    assert_eq!(wrapped[0].0, "fn ");
    assert_eq!(
        wrapped[0].1,
        vec![SyntaxSpanView {
            start_byte: 0,
            end_byte: 2,
            kind: SyntaxKind::Keyword
        }]
    );
    // Display-cell width ensures wide CJK characters never overflow max_cols by 2x.
    assert_eq!(wrapped[1].0, "你好");
    let styles = dummy_styles();
    for (seg, seg_spans) in &wrapped {
        assert!(paint_spans(seg, seg_spans, &styles).is_some());
    }
    assert_eq!(wrap_line_window("", &[], 8), vec![("", Vec::new())]);
}

#[test]
fn selected_comment_spans_switch_to_high_contrast_style_and_wcag_ratio() {
    use kpui::types::Color;

    let text = "// hello world comment";
    let spans = vec![SyntaxSpanView {
        start_byte: 0,
        end_byte: text.len() as u32,
        kind: SyntaxKind::Comment,
    }];
    let styles = dummy_styles();
    let sel = [(3_usize, 8_usize)];
    let painted = paint_spans_with_selection(text, &spans, &styles, &sel)
        .unwrap_or_else(|| panic!("expected valid split spans"));
    assert_eq!(painted.len(), 3);
    assert_eq!((painted[0].start_byte(), painted[0].end_byte(), painted[0].style()), (0, 3, styles.comment));
    assert_eq!((painted[1].start_byte(), painted[1].end_byte(), painted[1].style()), (3, 8, styles.comment_selected));
    assert_eq!((painted[2].start_byte(), painted[2].end_byte(), painted[2].style()), (8, text.len() as u32, styles.comment));

    // Verify dark-theme selected comment ink achieves >= 4.0:1 contrast over #4F7FBB selection.
    let sel_fg = crate::workbench_app::chrome::text::selected_comment_color(
        Color::from_rgba8_unpremultiplied(220, 223, 228, 255),
    );
    let rel_luma = |c: Color| -> f64 {
        let [r, g, b, _] = c.to_rgba8_premul();
        let lin = |u: u8| {
            let v = f64::from(u) / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    };
    let fg_l = rel_luma(sel_fg);
    let bg_l = rel_luma(Color::from_rgba8_unpremultiplied(0x4F, 0x7F, 0xBB, 255));
    let ratio = (fg_l.max(bg_l) + 0.05) / (fg_l.min(bg_l) + 0.05);
    assert!(ratio >= 4.0, "expected >= 4.0 contrast ratio over #4F7FBB, got {ratio:.2}");
}
