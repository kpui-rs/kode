// @author kongweiguang
#![cfg(test)]

//! Regression tests for delayed feedback, hover dwell, and Markdown safety.

use std::time::{Duration, Instant};

use kode_lsp::{
    CompletionEditItem, CompletionEditMode, HoverBlock, HoverDwellKey, TextEdit, Utf8Position,
    Utf8Range,
};

use super::LspBridge;
use crate::workbench_app::lsp::real_ops::async_navigation::NavigationKind;

/// Loading feedback stays hidden for 300 ms and then appears once.
#[test]
fn navigation_loading_waits_full_300ms() {
    let mut bridge = LspBridge::new();
    let start = Instant::now();
    bridge.begin_navigation_feedback(NavigationKind::Definition, Some((120, 80)), start);
    assert!(bridge.navigation_feedback_pending());
    assert!(!bridge.navigation_loading_visible());
    assert!(
        bridge
            .active_hover()
            .is_some_and(|hover| hover.card.blocks.is_empty())
    );
    assert!(!bridge.poll_navigation_feedback(start + Duration::from_millis(299)));
    assert!(!bridge.navigation_loading_visible());
    assert!(bridge.poll_navigation_feedback(start + Duration::from_millis(300)));
    assert!(bridge.navigation_loading_visible());
    let blocks = bridge
        .active_hover()
        .map(|hover| hover.card.blocks.len())
        .unwrap_or(0);
    assert_eq!(blocks, 1);
    bridge.finish_navigation_feedback();
    assert!(!bridge.navigation_feedback_pending());
    assert!(bridge.active_hover().is_none());
}

/// A changed document revision fences an in-flight navigation and clears feedback.
#[test]
fn document_revision_change_clears_pending_navigation_feedback() {
    let mut bridge = LspBridge::new();
    bridge.on_document_changed("file:///workspace/a.rs", 7, 1);
    bridge.begin_navigation_feedback(NavigationKind::Definition, None, Instant::now());
    bridge.on_document_changed("file:///workspace/a.rs", 8, 1);
    assert!(!bridge.navigation_feedback_pending());
    assert!(bridge.active_hover().is_none());
}

/// Hover dwell fires only after the configured 300 ms threshold.
#[test]
fn hover_dwell_fires_at_300ms_boundary() {
    let mut bridge = LspBridge::new();
    let start = Instant::now();
    let key = HoverDwellKey {
        view_id: 1,
        doc_rev: 2,
        byte_offset: 4,
    };
    bridge.schedule_hover_probe(key, start);
    assert!(
        bridge
            .poll_hover_due(start + Duration::from_millis(299))
            .is_none()
    );
    let trigger = bridge.poll_hover_due(start + Duration::from_millis(300));
    assert_eq!(trigger.map(|value| value.key), Some(key));
}

/// Hover Markdown links and autolinks are stripped rather than exposed as clickable commands.
#[test]
fn hover_markdown_neutralizes_links_and_autolinks() {
    let blocks = super::intelligence::parse_hover_markdown_blocks(
        "Run [docs](command:evil) or <https://example.com> now\n<tag>safe",
    );
    let lines = blocks
        .into_iter()
        .filter_map(|block| match block {
            HoverBlock::TextLine(line) => Some(line),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "Run docs or  now");
    assert_eq!(lines[1], "safe");
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("command:") || line.contains("http"))
    );
}

/// Wheel scrolling inside a hover card clamps to the parsed block count.
#[test]
fn hover_scroll_clamps_to_block_count() {
    let mut bridge = LspBridge::new();
    bridge.trigger_quick_doc("line one\nline two\nline three".to_owned(), 200, 160);
    for _ in 0..20 {
        let _ = bridge.scroll_hover_blocks(120.0);
    }
    assert_eq!(bridge.hover_scroll_offset(), 2);
    let _ = bridge.scroll_hover_blocks(-120.0);
    assert_eq!(bridge.hover_scroll_offset(), 1);
    let mut pending = LspBridge::new();
    pending.begin_navigation_feedback(NavigationKind::Definition, None, Instant::now());
    assert!(pending.hover_card_is_passive());
}

/// Accepting a completion with additional edits yields one merged undo-wide replacement.
#[test]
fn completion_acceptance_merges_additional_edits_for_single_undo() {
    let primary = Utf8Range::new(Utf8Position::new(1, 4), Utf8Position::new(1, 5))
        .unwrap_or_else(|err| panic!("primary range: {err:?}"));
    let import = Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 0))
        .unwrap_or_else(|err| panic!("import range: {err:?}"));
    let item = CompletionEditItem::with_primary_edit("add", TextEdit::new(primary, "add(1, 2)"))
        .with_additional_edits(vec![TextEdit::new(import, "use math::add;\n")]);
    let source = "fn main() {\n    a\n}\n";
    let mut bridge = LspBridge::new();
    bridge.on_document_changed("file:///workspace/a.rs", 3, 1);
    bridge.request_completion(vec![item]);
    let tx = bridge
        .accept_completion(source, 3, false, CompletionEditMode::Insert)
        .unwrap_or_else(|err| panic!("accept: {err:?}"));
    assert_eq!(tx.edits.len(), 1);
    assert!(tx.result_text.contains("use math::add;"));
    assert!(tx.result_text.contains("add(1, 2)"));
}
