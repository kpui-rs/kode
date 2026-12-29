// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the rich Markdown preview emitter helpers and wrapping/clipping layout.

use super::{clean_list_item_text, strip_inline_md};

#[test]
fn cleans_redundant_list_and_task_markers() {
    assert_eq!(clean_list_item_text("- [x] done item", true), "done item");
    assert_eq!(clean_list_item_text("- [ ] todo item", true), "todo item");
    assert_eq!(
        clean_list_item_text("* [X] upper check", true),
        "upper check"
    );
    assert_eq!(clean_list_item_text("[ ] bare task", true), "bare task");
    assert_eq!(
        clean_list_item_text("- **bold** bullet", false),
        "bold bullet"
    );
    assert_eq!(
        clean_list_item_text("1. ordered item", false),
        "ordered item"
    );
    assert_eq!(clean_list_item_text("-", false), "");
}

#[test]
fn strips_nested_badges_images_and_links() {
    assert_eq!(
        strip_inline_md("[![License](https://img.shields.io/a)](https://example.com)"),
        "[License]"
    );
    assert_eq!(
        strip_inline_md("See [Docs](https://example.com/docs) and ![Logo](logo.png)"),
        "See Docs and [Logo]"
    );
}

#[test]
fn fenced_code_block_tokenizes_rust_with_multiple_syntax_spans() {
    let mut state = kode_editor::LexerState::INITIAL;
    let line = "pub fn demo(x: usize) -> usize { let y = 42; x + y }";
    let spans = crate::workbench_app::syntax::syntax_line("fence.rs", line, &mut state)
        .unwrap_or_else(|e| panic!("syntax_line failed: {e}"));
    assert!(
        spans.len() >= 4,
        "expected multiple syntax spans, got {spans:?}"
    );
    let bounds = kpui::types::text_span::compute_grapheme_boundaries(line);
    let mapped: Vec<kpui::prelude::TextPaintSpan> = spans
        .iter()
        .map(|s| {
            kpui::prelude::TextPaintSpan::new(s.start_byte, s.end_byte, kpui::prelude::StyleId(1))
        })
        .collect();
    assert!(kpui::prelude::validate_text_paint_spans(line, &mapped, &bounds).is_ok());
}
