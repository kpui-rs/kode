// @author kongweiguang

use super::*;
use kpui::layout::RowSource;

/// Supplies one deterministic token span to exercise the public injection boundary.
#[derive(Debug)]
struct MockSyntaxProvider;

impl PreviewSyntaxProvider for MockSyntaxProvider {
    /// Marks the Rust `let` keyword while leaving all other text untouched.
    fn tokenize_line(&self, language: &str, line: &str) -> Vec<CodeSpan> {
        if language == "rust" && line.starts_with("let ") {
            vec![CodeSpan {
                range: 0..3,
                kind: CodeSpanKind::Keyword,
            }]
        } else {
            Vec::new()
        }
    }
}

/// Checks `CommonMark` structures and bidirectional block/source line mapping.
#[test]
fn pulldown_markdown_blocks_cover_commonmark_structures_and_keep_line_navigation() {
    let source = concat!(
        "# Title\n\n",
        "A **paragraph** with `inline code` and [a link](https://example.test).\n\n",
        "- [ ] pending\n- [x] complete\n1. ordered\n\n",
        "> quoted text\n\n",
        "| left | right |\n| --- | --- |\n| a | b |\n\n",
        "```rust\nlet answer = 42;\n```\n"
    );
    let preview = parse_markdown(source).expect("CommonMark preview should parse");
    let kinds: Vec<_> = preview.blocks().iter().map(MarkdownBlock::kind).collect();
    assert!(matches!(
        kinds.first(),
        Some(MarkdownBlockKind::Heading { level: 1 })
    ));
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, MarkdownBlockKind::Paragraph))
    );
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, MarkdownBlockKind::List { ordered: false }))
    );
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, MarkdownBlockKind::List { ordered: true }))
    );
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, MarkdownBlockKind::Blockquote))
    );
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, MarkdownBlockKind::Table))
    );

    let code_index = kinds
        .iter()
        .position(
            |kind| matches!(kind, MarkdownBlockKind::FencedCode { language } if language == "rust"),
        )
        .expect("fenced code block should be present");
    let code = &preview.blocks()[code_index];
    assert_eq!(code.lines().len(), 1);
    assert_eq!(code.lines()[0].text(), "let answer = 42;");
    assert!(code.source_range().start < code.source_range().end);
    assert_eq!(
        preview.block_for_source_offset(code.source_range().start),
        Some(code_index as u64)
    );
    assert_eq!(
        preview.source_offset_for_block(code_index as u64),
        Some(code.source_range().start)
    );
    assert_eq!(
        preview.block_for_source_line(code.lines()[0].source_line()),
        Some(code_index as u64)
    );
    assert_eq!(
        preview.source_line_for_block(code_index as u64),
        Some(code.source_lines().start)
    );
    assert_eq!(preview.row_count(), preview.virtual_index().row_count());
    assert_eq!(
        preview.key_at(code_index as u64).map(|key| key.value()),
        Some(code_index as u64 + 1)
    );

    let tasks = preview
        .blocks()
        .iter()
        .find(|block| matches!(block.kind(), MarkdownBlockKind::List { ordered: false }))
        .expect("task list should be present");
    assert_eq!(tasks.lines()[0].task_state(), Some(false));
    assert_eq!(tasks.lines()[1].task_state(), Some(true));
}

/// Verifies syntax spans are injected while code text remains HTML-escaped.
#[test]
fn markdown_html_uses_injected_syntax_spans_and_escapes_code_text() {
    let source = "# Preview\n\n| a | b |\n| --- | --- |\n| x | y |\n\n```rust\nlet value = \"<safe>\";\n```\n";
    let preview = parse_markdown(source).expect("CommonMark preview should parse");
    let html = preview.render_html(&MockSyntaxProvider);
    assert!(html.contains("<h1>Preview</h1>"));
    assert!(html.contains("<table>"));
    assert!(html.contains("<pre><code class=\"language-rust\">"));
    assert!(html.contains("<span class=\"syntax-keyword\">let</span>"));
    assert!(html.contains("&lt;safe&gt;"));
    assert!(!html.contains("<safe>"));

    let code_index = preview
        .blocks()
        .iter()
        .position(|block| matches!(block.kind(), MarkdownBlockKind::FencedCode { .. }))
        .expect("fenced code block should be present") as u64;
    let spans = preview
        .tokenize_code_line(code_index, 0, &MockSyntaxProvider)
        .expect("code line should tokenize");
    assert_eq!(
        spans,
        vec![CodeSpan {
            range: 0..3,
            kind: CodeSpanKind::Keyword
        }]
    );
    assert!(
        PlainSyntaxProvider
            .tokenize_line("rust", "let value = 1;")
            .is_empty()
    );
}

/// Confirms chunk input reaches the same parser and offset mapping as whole input.
#[test]
fn markdown_chunk_input_uses_the_same_offset_aware_commonmark_parser() {
    let source = "# one\n\n- [ ] task\n\n```toml\nname = \"demo\"\n```\n";
    let mut parser = MarkdownParser::default();
    for chunk in source.as_bytes().chunks(5) {
        let text = core::str::from_utf8(chunk).expect("ASCII Markdown chunk should be valid UTF-8");
        parser.push_chunk(text);
    }
    let preview = parser.finish().expect("chunked Markdown should parse");
    assert_eq!(preview.source(), source);
    assert!(preview.blocks().iter().any(|block| {
        matches!(block.kind(), MarkdownBlockKind::FencedCode { language } if language == "toml")
    }));
    assert_eq!(
        preview.block_for_source_offset(source.find("name =").expect("code offset")),
        Some(2)
    );
}
