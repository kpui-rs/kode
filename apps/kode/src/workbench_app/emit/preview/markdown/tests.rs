// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the rich Markdown preview emitter (inline spans, syntax fences, and copy/TOC).

use kode_preview::{INLINE_BOLD, INLINE_CODE, INLINE_ITALIC, INLINE_LINK, parse_inline};

#[test]
fn inline_parser_preserves_formatting_and_badge_links_for_emission() {
    let badge = parse_inline("[![License](https://img.shields.io/a)](https://example.com)");
    assert_eq!(badge.text, "[License]");
    assert!(badge.spans.iter().any(|s| s.has(INLINE_LINK)));

    let mixed = parse_inline("See **bold** *italic* `code` [Docs](https://example.com/docs)");
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_BOLD)));
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_ITALIC)));
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_CODE)));
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_LINK)));
    assert!(!mixed.text.contains("https://example.com/docs"));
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

#[test]
fn tall_block_stays_visible_while_intersecting_viewport() {
    // Tall code block spanning y=100..900 must remain visible when viewport is 600..1800.
    assert!(super::block_intersects_viewport(100.0, 900.0, 480.0, 1800.0));
    assert!(!super::block_intersects_viewport(100.0, 470.0, 480.0, 1800.0));
    assert!(!super::block_intersects_viewport(1810.0, 2000.0, 480.0, 1800.0));
}

#[test]
fn relative_markdown_link_resolves_against_active_file_dir_and_blocks_escape() {
    let resolved = super::resolve_relative_link_target(
        "c:/workspace/repo",
        "docs/guide.md",
        "./sub/other.md#sec",
    );
    assert_eq!(resolved.as_deref(), Some("docs/sub/other.md"));
    let sibling = super::resolve_relative_link_target(
        "c:/workspace/repo",
        "docs/sub/guide.md",
        "../index.md",
    );
    assert_eq!(sibling.as_deref(), Some("docs/index.md"));
    assert_eq!(
        super::resolve_relative_link_target("c:/workspace/repo", "docs/guide.md", "../../etc.md"),
        None
    );
}
