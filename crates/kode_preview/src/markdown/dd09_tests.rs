// @author kongweiguang

//! DD-09 unit tests: `SplitScroll` bottom alignment, rich inline spans, GFM tables,
//! ordered list numbering, Mermaid parsing, CRLF task toggles, and path traversal guards.

use std::path::Path;

use crate::markdown::{
    AdaptiveParseBudget, COALESCE_DEBOUNCE_MS, INLINE_BOLD, INLINE_CODE, INLINE_ITALIC,
    INLINE_LINK, INLINE_STRIKE, LinkKind, MermaidKind, PreviewSyncAnchor, RichMarkdownBlock,
    SplitScroll, SyncLatch, TableColumnAlign, active_toc_index, build_rich_markdown, heading_slug,
    parse_inline, parse_markdown, parse_mermaid, toggle_task_checkbox_line,
};
use crate::media::{
    LocalPathError, decode_local_image_file, resolve_local_image_path,
    resolve_local_markdown_link,
};

#[test]
fn split_scroll_interpolates_aligns_bottom_and_roundtrips_without_oscillation() {
    let anchors = vec![
        PreviewSyncAnchor {
            source_line: 1,
            preview_y: 0.0,
        },
        PreviewSyncAnchor {
            source_line: 50,
            preview_y: 900.0,
        },
        PreviewSyncAnchor {
            source_line: 200,
            preview_y: 3600.0,
        },
    ];
    let split = SplitScroll::new(&anchors, 200.0, 40.0, 4200.0);
    // Midpoint stays strictly between surrounding anchor coordinates.
    let mid_y = split.preview_y_for_source_line(25.0);
    assert!(mid_y > 0.0 && mid_y < 900.0, "unexpected mid_y={mid_y}");
    let back_mid = split.source_line_for_preview_y(mid_y);
    assert!(
        (back_mid - 25.0).abs() <= 1.0,
        "mid roundtrip drifted: {back_mid}"
    );
    // Bottom alignment: both panes reach exact max scroll together despite 600 px tail surplus.
    assert_eq!(split.preview_y_for_source_line(200.0), 4200.0);
    assert_eq!(split.source_line_for_preview_y(4200.0), 200.0);
    // Last-screen blend stays monotonic across the final 40 lines.
    let y170 = split.preview_y_for_source_line(170.0);
    let y190 = split.preview_y_for_source_line(190.0);
    assert!(y170 < y190 && y190 < 4200.0);
    let back_190 = split.source_line_for_preview_y(y190);
    assert!(
        (back_190 - 190.0).abs() <= 2.5,
        "tail roundtrip drifted: {back_190}"
    );
    // Quantized latch suppresses sub-pixel jitter ping-pong.
    let a = SyncLatch::from_state(7, 42.001, 4200.0);
    let b = SyncLatch::from_state(7, 42.012, 4200.1);
    assert_eq!(a, b);
    let c = SyncLatch::from_state(7, 43.0, 4200.0);
    assert_ne!(a, c);
}

#[test]
fn adaptive_parse_budget_uses_inline_fast_path_and_80ms_coalesce() {
    let mut budget = AdaptiveParseBudget::default();
    budget.record_parse_ms(2);
    assert!(budget.should_parse_now(100));
    budget.record_parse_ms(20);
    assert!(!budget.should_parse_now(100));
    assert!(budget.has_pending());
    assert!(!budget.should_parse_now(100 + COALESCE_DEBOUNCE_MS - 1));
    assert!(budget.should_parse_now(100 + COALESCE_DEBOUNCE_MS));
    assert!(!budget.has_pending());
}

#[test]
fn rich_inline_preserves_nested_emphasis_strike_code_and_links() {
    let inline = parse_inline(
        "Hello ***both*** and ~~old~~ with `let x = 1;` and [Docs](https://example.com/docs) plus [Guide](./guide.md#intro) and [Jump](#sec-1).",
    );
    assert!(inline.text.contains("both"));
    assert!(inline.text.contains("old"));
    assert!(inline.text.contains("let x = 1;"));
    assert!(!inline.text.contains("https://example.com/docs"));
    assert!(
        inline
            .spans
            .iter()
            .any(|s| s.has(INLINE_BOLD) && s.has(INLINE_ITALIC) && &inline.text[s.start..s.end] == "both")
    );
    assert!(
        inline
            .spans
            .iter()
            .any(|s| s.has(INLINE_STRIKE) && &inline.text[s.start..s.end] == "old")
    );
    assert!(
        inline
            .spans
            .iter()
            .any(|s| s.has(INLINE_CODE) && &inline.text[s.start..s.end] == "let x = 1;")
    );
    let links: Vec<_> = inline.links.iter().map(|l| (l.kind, l.url.as_str())).collect();
    assert_eq!(
        links,
        vec![
            (LinkKind::External, "https://example.com/docs"),
            (LinkKind::LocalFile, "./guide.md#intro"),
            (LinkKind::Anchor, "#sec-1"),
        ]
    );
    assert!(inline.spans.iter().any(|s| s.has(INLINE_LINK) && s.link_index == Some(0)));
}

#[test]
fn rich_markdown_keeps_h1_to_h6_ordered_numbers_table_alignments_and_mermaid() {
    let source = concat!(
        "# H1 Title\n",
        "## H2 Title\n",
        "### H3 Title\n",
        "#### H4 Title\n",
        "##### H5 Title\n",
        "###### H6 Title\n\n",
        "3. Third\n",
        "4. Fourth\n",
        "5. Fifth\n\n",
        "| Name | Count | Status |\n",
        "| :--- | :---: | ---: |\n",
        "| **api** | `42` | ~~old~~ |\n\n",
        "```mermaid\n",
        "flowchart LR\n",
        "    A[Source] --> B[Preview]\n",
        "    B -->|sync| A\n",
        "```\n"
    );
    let preview = parse_markdown(source).unwrap_or_else(|e| panic!("{e}"));
    let doc = build_rich_markdown(&preview);

    let levels: Vec<u8> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            RichMarkdownBlock::Heading { level, .. } => Some(*level),
            _ => None,
        })
        .collect();
    assert_eq!(levels, vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(doc.toc.len(), 3);
    assert_eq!(doc.toc[0].slug, "h1-title");
    assert_eq!(heading_slug("中文 标题 v2!"), "中文-标题-v2");
    assert_eq!(active_toc_index(&doc.toc, doc.toc[1].preview_y), Some(1));

    let order_nums: Vec<u64> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            RichMarkdownBlock::ListItem {
                ordered: true,
                order_index,
                ..
            } => Some(*order_nums_helper(order_index)),
            _ => None,
        })
        .collect();
    assert_eq!(order_nums, vec![3, 4, 5]);

    let table = doc.blocks.iter().find_map(|b| match b {
        RichMarkdownBlock::Table {
            alignments,
            header_inlines,
            row_inlines,
            ..
        } => Some((alignments, header_inlines, row_inlines)),
        _ => None,
    });
    let (alignments, headers, rows) = table.unwrap_or_else(|| panic!("expected table"));
    assert_eq!(
        alignments,
        &vec![
            TableColumnAlign::Left,
            TableColumnAlign::Center,
            TableColumnAlign::Right
        ]
    );
    assert_eq!(headers[0].text, "Name");
    assert!(rows[0][0].spans.iter().any(|s| s.has(INLINE_BOLD)));
    assert!(rows[0][1].spans.iter().any(|s| s.has(INLINE_CODE)));
    assert!(rows[0][2].spans.iter().any(|s| s.has(INLINE_STRIKE)));

    let mermaid = doc.blocks.iter().find_map(|b| match b {
        RichMarkdownBlock::Mermaid { diagram, .. } => Some(diagram),
        _ => None,
    });
    let diagram = mermaid.unwrap_or_else(|| panic!("expected mermaid block"));
    assert_eq!(diagram.kind, MermaidKind::Flowchart);
    assert_eq!(diagram.direction.as_deref(), Some("LR"));
    assert_eq!(diagram.nodes.len(), 2);
    assert_eq!(diagram.edges.len(), 2);
    assert_eq!(diagram.edges[1].label.as_deref(), Some("sync"));
}

const fn order_nums_helper(v: &u64) -> &u64 {
    v
}

#[test]
fn mermaid_sequence_parser_extracts_participants_and_messages() {
    let diag = parse_mermaid(
        "sequenceDiagram\n  participant Editor as Source Editor\n  Editor->>Preview: scroll_y\n  Preview-->>Editor: synced\n",
    );
    assert_eq!(diag.kind, MermaidKind::Sequence);
    assert_eq!(diag.nodes[0].label, "Source Editor");
    assert_eq!(diag.edges.len(), 2);
    assert_eq!(diag.edges[0].label.as_deref(), Some("scroll_y"));
}

#[test]
fn toggle_task_checkbox_line_preserves_crlf_line_endings() {
    let src = "# Tasks\r\n- [ ] first\r\n- [x] second\r\n";
    let toggled = toggle_task_checkbox_line(src, 2).unwrap_or_else(|| panic!("toggle failed"));
    assert_eq!(toggled, "# Tasks\r\n- [x] first\r\n- [x] second\r\n");
    let untoggled = toggle_task_checkbox_line(&toggled, 3).unwrap_or_else(|| panic!("untoggle failed"));
    assert_eq!(untoggled, "# Tasks\r\n- [x] first\r\n- [ ] second\r\n");
    assert!(toggle_task_checkbox_line(src, 1).is_none());
}

#[test]
fn local_image_and_markdown_link_resolver_blocks_traversal_and_remote_urls() {
    let root = Path::new("c:/workspace/repo");
    let md_dir = Path::new("c:/workspace/repo/docs");
    let ok = resolve_local_image_path(root, md_dir, "./img/logo.png")
        .unwrap_or_else(|e| panic!("expected valid path, got {e:?}"));
    assert!(ok.ends_with("logo.png"));
    assert_eq!(
        resolve_local_image_path(root, md_dir, "../../secret.png"),
        Err(LocalPathError::EscapesWorkspace)
    );
    assert_eq!(
        resolve_local_image_path(root, md_dir, "https://example.com/a.png"),
        Err(LocalPathError::RemoteOrUnsupportedScheme)
    );
    assert_eq!(
        resolve_local_image_path(root, md_dir, "data:image/png;base64,AA=="),
        Err(LocalPathError::RemoteOrUnsupportedScheme)
    );
    assert_eq!(
        resolve_local_image_path(root, md_dir, ""),
        Err(LocalPathError::EmptyOrInvalid)
    );
    assert_eq!(
        resolve_local_markdown_link(root, md_dir, "./sub/guide.md#install"),
        Some(("docs/sub/guide.md".to_owned(), Some("install".to_owned())))
    );
    assert_eq!(
        resolve_local_markdown_link(root, md_dir, "../../etc/passwd"),
        None
    );

    let tmp = std::env::temp_dir().join(format!("kode_dd09_svg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::create_dir_all(tmp.join("docs/sub"));
    let svg_path = tmp.join("icon.svg");
    let _ = std::fs::write(&svg_path, "<svg><rect width=\"8\" height=\"8\"/></svg>");
    let target_md = tmp.join("docs/sub/guide.md");
    let _ = std::fs::write(&target_md, "# Guide\n");
    let asset = decode_local_image_file(&svg_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(asset, crate::media::DecodedLocalAsset::Svg { .. }));
    // Real existing files on Windows return `\\?\` from canonicalize(); relative link must succeed.
    assert_eq!(
        resolve_local_markdown_link(&tmp, &tmp.join("docs"), "./sub/guide.md#install"),
        Some(("docs/sub/guide.md".to_owned(), Some("install".to_owned())))
    );
    assert_eq!(
        resolve_local_markdown_link(&tmp, &tmp.join("docs"), "../../outside.md"),
        None
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn long_ordered_list_item_never_repeats_number_on_continuation_chunks() {
    let long = "x".repeat(700);
    let md = format!("1. {long}\n2. second item\n");
    let preview = parse_markdown(&md).unwrap_or_else(|e| panic!("{e}"));
    let doc = build_rich_markdown(&preview);
    let order_nums: Vec<u64> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            RichMarkdownBlock::ListItem {
                ordered: true,
                order_index,
                ..
            } => Some(*order_index),
            _ => None,
        })
        .collect();
    assert_eq!(order_nums, vec![1, 2]);
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, RichMarkdownBlock::Paragraph { .. })),
        "continuation chunk must emit a plain Paragraph without repeating item marker"
    );
}
