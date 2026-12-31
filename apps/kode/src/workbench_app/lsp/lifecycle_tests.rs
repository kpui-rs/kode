// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive regression tests for DD-10 (`LspHub` pool, completion origin/snippets,
//! auto signature help, exact diagnostics/Quick Fix, and explicit hover anchors).

use std::path::Path;
use std::time::{Duration, Instant};

use kode_buffer::{ByteOffset, EditTransaction, TextBuffer, UndoTree};
use kode_lsp::{
    CompletionEditItem, CompletionEditMode, ParameterInformation, SignatureHelpResult,
    SignatureInformation, TextEdit, Utf8Position, Utf8Range,
};
use kpui::prelude::{Point, Px, Size};

use super::hub_bridge::{LspHubPool, LspPoolKey};
use super::sync::incremental::compute_incremental_change;
use super::LspIntegration;
use crate::workbench_app::emit::bottom::problems::split_display_path;
use crate::workbench_app::emit::overlays::lsp_popups::completion::completion_kind_badge;
use crate::workbench_app::emit::overlays::lsp_popups::extra::compute_signature_origin;
use crate::workbench_app::emit::overlays::lsp_popups::hover::resolve_hover_anchor_explicit;
use crate::workbench_app::lsp_bridge::completion_edit::sliding_window;
use crate::workbench_app::lsp_bridge::{HoverAnchor, LspBridge};

#[test]
fn hub_pool_keeps_multiple_language_servers_alive_without_restart() {
    let mut pool = LspHubPool::new();
    let rust_key = LspPoolKey::new("rust-analyzer", Path::new("C:/mono/crates/core"));
    let ts_key = LspPoolKey::new("typescript-language-server", Path::new("C:/mono/apps/web"));

    let mut rust_lsp = LspIntegration::new().unwrap_or_else(|e| panic!("rust lsp: {e}"));
    rust_lsp.initialized = true;
    rust_lsp.mark_test_transport_running();
    let mut ts_lsp = LspIntegration::new().unwrap_or_else(|e| panic!("ts lsp: {e}"));
    ts_lsp.initialized = true;
    ts_lsp.mark_test_transport_running();

    pool.insert_parked(ts_key.clone(), ts_lsp);
    pool.set_active_key(Some(rust_key.clone()));
    assert_eq!(pool.parked_len(), 1);
    assert!(pool.has_running(&ts_key));

    // Switch from Rust to TS: Rust is parked alive, TS is checked out immediately.
    let switched_to_ts = pool
        .swap_to_parked(&ts_key, rust_lsp)
        .unwrap_or_else(|| panic!("expected zero-restart checkout for TS server"));
    assert!(switched_to_ts.is_external_running());
    assert_eq!(pool.active_key(), Some(&ts_key));
    assert!(pool.has_running(&rust_key));
    assert_eq!(pool.parked_len(), 1);

    // Switch back to Rust: TS is parked alive, Rust returns Ready without restarting.
    let switched_to_rust = pool
        .swap_to_parked(&rust_key, switched_to_ts)
        .unwrap_or_else(|| panic!("expected zero-restart checkout for Rust server"));
    assert!(switched_to_rust.is_external_running());
    assert_eq!(pool.active_key(), Some(&rust_key));
    assert!(pool.has_running(&ts_key));

    pool.stop_all();
    assert_eq!(pool.parked_len(), 0);
}

#[test]
fn incremental_did_change_computes_minimal_utf16_diff() {
    assert!(compute_incremental_change("fn main() {}", "fn main() {}").is_none());

    let diff = compute_incremental_change("let a = \"hi\";", "let a = \"hi世界\";")
        .unwrap_or_else(|| panic!("expected incremental diff"));
    let range = diff.range.unwrap_or_else(|| panic!("expected range"));
    assert_eq!(range.start.line, 0);
    assert_eq!(diff.text, "世界");
}

#[test]
fn completion_origin_filters_client_side_and_expands_snippets_without_version_mismatch() {
    let mut bridge = LspBridge::new();
    bridge.set_server_triggers(vec!['.', '@'], vec!['(', ',']);
    let now = Instant::now();

    assert_eq!(bridge.on_completion_char_typed('.', "", now), Some(Some('.')));
    assert_eq!(bridge.on_completion_char_typed('@', "", now), Some(Some('@')));
    assert_eq!(bridge.on_completion_char_typed('f', "f", now), Some(None));
    assert!(bridge.poll_completion_due(now + Duration::from_millis(120)).is_some());

    let primary_range = Utf8Range::new(Utf8Position::new(1, 4), Utf8Position::new(1, 5))
        .unwrap_or_else(|e| panic!("range: {e:?}"));
    let import_range = Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 0))
        .unwrap_or_else(|e| panic!("range: {e:?}"));
    let item = CompletionEditItem {
        label: "format_name".to_owned(),
        kind: Some(3),
        insert_text: Some("format_name(${1:input})".to_owned()),
        insert_text_format: Some(2),
        primary_edit: Some(TextEdit::new(primary_range, "format_name(${1:input})")),
        additional_edits: vec![TextEdit::new(import_range, "use fmt::format_name;\n")],
        ..CompletionEditItem::default()
    };

    bridge
        .open_completion_with_origin(10, 4, vec![item], "f", Some('.'), false)
        .unwrap_or_else(|e| panic!("open: {e:?}"));

    // User keeps typing "or" after opening at version 10 (now version 12).
    assert_eq!(bridge.on_completion_char_typed('o', "fo", now), None);
    assert_eq!(bridge.on_completion_char_typed('r', "for", now), None);
    assert_eq!(
        bridge.completion_origin().map(|o| o.extra_typed_chars),
        Some(2)
    );
    assert!(bridge.completion_is_open());

    let live_source = "fn main() {\n    for\n}\n";
    let outcome = bridge
        .accept_completion_at_cursor(
            live_source,
            12,
            Utf8Position::new(1, 7),
            false,
            CompletionEditMode::Insert,
        )
        .unwrap_or_else(|e| panic!("accept should never raise VersionMismatch: {e:?}"));

    assert!(
        !outcome.transaction.result_text.contains("$1"),
        "raw snippet placeholder leaked: {}",
        outcome.transaction.result_text
    );
    assert!(outcome.transaction.result_text.contains("format_name(input)"));
    assert!(outcome.transaction.result_text.contains("use fmt::format_name;\n"));
    assert!(outcome.snippet_caret_offset.is_some());
    assert_eq!(outcome.additional_edits.len(), 1);
    assert_eq!(completion_kind_badge(Some(3)), "fn");
    assert_eq!(completion_kind_badge(Some(15)), "sn");

    // Verify auto-import folds cleanly into the same undo step via amend_last_transaction.
    let mut buffer = TextBuffer::new(live_source).unwrap_or_else(|e| panic!("buffer: {e}"));
    let mut undo = UndoTree::new();
    let main_tx = EditTransaction::single(
        buffer.revision(),
        ByteOffset(16),
        ByteOffset(19),
        "format_name(input)",
    );
    undo.apply(&mut buffer, main_tx)
        .unwrap_or_else(|e| panic!("apply main: {e:?}"));
    let import_tx = EditTransaction::single(
        buffer.revision(),
        ByteOffset::ZERO,
        ByteOffset::ZERO,
        "use fmt::format_name;\n",
    );
    undo.amend_last_transaction(&mut buffer, import_tx)
        .unwrap_or_else(|e| panic!("amend import: {e:?}"));
    assert!(buffer.read_text().unwrap_or_default().contains("use fmt::format_name;\n"));
    assert!(undo.undo(&mut buffer).unwrap_or_else(|e| panic!("undo: {e:?}")));
    assert_eq!(buffer.read_text().unwrap_or_default(), live_source);
}

#[test]
fn completion_sliding_window_never_truncates_past_seven_items() {
    let win = sliding_window(25, 14, 10);
    assert_eq!(win, 5..15);
    assert!(win.contains(&14));
}

#[test]
fn signature_help_debounces_cycles_overloads_and_clamps_right_edge() {
    let mut bridge = LspBridge::new();
    let now = Instant::now();
    bridge.signature_help_mut().schedule_trigger(now, Some(10));
    assert!(!bridge.signature_help_mut().poll_due(now + Duration::from_millis(50)));
    assert!(bridge.signature_help_mut().poll_due(now + Duration::from_millis(90)));

    let result = SignatureHelpResult {
        signatures: vec![
            "fn parse(src: &str) -> Ast".to_owned(),
            "fn parse(src: &str, strict: bool) -> Ast".to_owned(),
        ],
        active_signature: 0,
        active_parameter: 1,
        signature_details: vec![
            SignatureInformation {
                label: "fn parse(src: &str) -> Ast".to_owned(),
                documentation: None,
                parameters: Vec::new(),
                active_parameter: Some(0),
            },
            SignatureInformation {
                label: "fn parse(src: &str, strict: bool) -> Ast".to_owned(),
                documentation: None,
                parameters: vec![
                    ParameterInformation {
                        label: "src: &str".to_owned(),
                        documentation: None,
                    },
                    ParameterInformation {
                        label: "strict: bool".to_owned(),
                        documentation: None,
                    },
                ],
                active_parameter: Some(1),
            },
        ],
    };
    bridge.open_signature_help_result(result);
    assert!(bridge.signature_help_mut().cycle_next_overload());
    assert_eq!(bridge.signature_help().active_signature, 1);
    assert_eq!(bridge.signature_help().active_parameter, 1);
    assert!(bridge.signature_help_mut().cycle_prev_overload());
    assert_eq!(bridge.signature_help().active_signature, 0);

    let clamped = compute_signature_origin(
        Point::new(Px(1180.0), Px(300.0)),
        420.0,
        52.0,
        Size::new(Px(1280.0), Px(720.0)),
    );
    assert!(clamped.x.0 + 420.0 <= 1280.0);
}

#[test]
fn subdir_problems_display_splits_basename_and_parent_dir() {
    let (base, dir) = split_display_path("C:/repo/src/sub/demo.rs", "C:/repo");
    assert_eq!((base, dir.as_str()), ("demo.rs", "src/sub"));
}

#[test]
fn nested_monorepo_root_detection_prefers_subproject_manifest() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("kode-dd10-mono-{}-{nonce}", std::process::id()));
    let sub_web = root.join("packages/web/src");
    let sub_rust = root.join("crates/core/src");
    std::fs::create_dir_all(&sub_web).unwrap_or_else(|e| panic!("mkdir web: {e}"));
    std::fs::create_dir_all(&sub_rust).unwrap_or_else(|e| panic!("mkdir rust: {e}"));
    std::fs::write(root.join("packages/web/package.json"), "{}").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(root.join("crates/core/Cargo.toml"), "[package]\nname='c'\n")
        .unwrap_or_else(|e| panic!("{e}"));

    let web_doc = sub_web.join("index.ts");
    let rust_doc = sub_rust.join("lib.rs");
    let resolved_web = super::intel_worker::resolve_lsp_workspace_root(
        Some(&root),
        Some(&web_doc),
        &["package.json".to_owned()],
    );
    let resolved_rust = super::intel_worker::resolve_lsp_workspace_root(
        Some(&root),
        Some(&rust_doc),
        &["Cargo.toml".to_owned()],
    );
    assert_eq!(resolved_web, Some(root.join("packages/web")));
    assert_eq!(resolved_rust, Some(root.join("crates/core")));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn hover_anchor_caret_works_on_line_200_and_scrolls_smoothly_line_by_line() {
    let mut bridge = LspBridge::new();
    let long_code = (0..12)
        .map(|i| format!("let line_{i} = {i};"))
        .collect::<Vec<_>>()
        .join("\n");
    bridge.trigger_quick_doc(format!("```rust\n{long_code}\n```"), 12, 200);
    let hover = bridge
        .active_hover()
        .unwrap_or_else(|| panic!("expected active hover"));
    assert_eq!(hover.anchor, HoverAnchor::Caret);

    let caret = Point::new(Px(520.0), Px(410.0));
    let resolved =
        resolve_hover_anchor_explicit(hover, caret, 18.0, Size::new(Px(1280.0), Px(720.0)));
    assert!(
        resolved.x.0 >= 400.0 && resolved.y.0 >= 100.0,
        "Ctrl+Q hover at line 200 flew away from caret: {resolved:?}"
    );

    assert!(bridge.scroll_hover_blocks(18.0));
    assert_eq!(bridge.hover_scroll_offset(), 1);
    assert!(bridge.scroll_hover_blocks(18.0));
    assert_eq!(bridge.hover_scroll_offset(), 2);
}
