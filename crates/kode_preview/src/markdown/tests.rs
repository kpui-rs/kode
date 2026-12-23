// @author kongweiguang

use super::*;
use kpui::layout::RowSource;

#[test]
fn streaming_markdown_blocks_keep_line_numbers_and_bidirectional_sync() {
    let source = "# Title\n\nA paragraph\ncontinued text\n\n- [ ] task\n- [x] done\n1. ordered\n> quoted\n| left | right |\n| --- | --- |\n| a | b |\n```rust\nfn main() {}\nlet answer = 42;\n```\n";
    let mut parser = MarkdownParser::default();
    for chunk in source.as_bytes().chunks(7) {
        let text = core::str::from_utf8(chunk)
            .unwrap_or_else(|error| panic!("test chunk split UTF-8: {error}"));
        parser.push_chunk(text);
    }
    let preview = parser
        .finish()
        .unwrap_or_else(|error| panic!("Markdown parse failed: {error}"));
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
        .unwrap_or_else(|| panic!("fenced code block missing"));
    let code = &preview.blocks()[code_index];
    assert_eq!(code.lines().len(), 2);
    assert_eq!(code.lines()[0].text(), "fn main() {}");
    assert_eq!(
        code.lines()[0].source_line() + 1,
        code.lines()[1].source_line()
    );
    assert_eq!(preview.block_for_source_line(1), Some(0));
    assert_eq!(
        preview.source_line_for_block(code_index as u64),
        Some(code.source_lines().start)
    );
    assert_eq!(preview.row_count(), preview.virtual_index().row_count());
    assert_eq!(
        preview.key_at(code_index as u64).map(|key| key.value()),
        Some(code_index as u64 + 1)
    );
    assert_eq!(code.lines()[0].task_state(), None);
}

#[test]
fn markdown_task_lines_and_fenced_code_hook_emit_typed_spans() {
    let preview =
        parse_markdown("- [ ] pending\n- [x] complete\n```rust\nlet answer = 42; // note\n```\n")
            .unwrap_or_else(|error| panic!("Markdown parse failed: {error}"));
    let tasks = preview
        .blocks()
        .iter()
        .find(|block| matches!(block.kind(), MarkdownBlockKind::List { ordered: false }))
        .unwrap_or_else(|| panic!("task list missing"));
    assert_eq!(tasks.lines()[0].task_state(), Some(false));
    assert_eq!(tasks.lines()[1].task_state(), Some(true));
    let code_index = preview
        .blocks()
        .iter()
        .position(|block| matches!(block.kind(), MarkdownBlockKind::FencedCode { .. }))
        .unwrap_or_else(|| panic!("fenced code missing")) as u64;
    let spans = preview
        .tokenize_code_line(code_index, 0, &SimpleCodeTokenizer)
        .unwrap_or_else(|| panic!("code line missing"));
    assert!(spans.iter().any(|span| span.kind == CodeSpanKind::Keyword));
    assert!(spans.iter().any(|span| span.kind == CodeSpanKind::Number));
    assert!(spans.iter().any(|span| span.kind == CodeSpanKind::Comment));
    assert!(
        spans
            .iter()
            .all(|span| span.range.end <= "let answer = 42; // note".len())
    );
}
