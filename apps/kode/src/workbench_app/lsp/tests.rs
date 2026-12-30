// @author kongweiguang
#![deny(unsafe_code)]

//! WP-F2 tests: real LSP handshake/sync, 6-way diagnostics fan-out, popups, and Problems panel.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kode_lsp::{
    DiagnosticInput, DiagnosticsParams, HoverDwellKey, JsonRpcMessage, LspPosition, LspRange,
    NavLocation, StampedDiagnostics,
};
use kpui::prelude::{Point, Px, Size};

use super::sync::{
    DID_CHANGE_COALESCE, DiagnosticSeverityKind, DidChangeCoalescer, FORMAT_ON_SAVE_TIMEOUT,
    FULL_SYNC_EDIT_THRESHOLD, run_format_on_save_guarded,
};
use super::*;
use crate::workbench_app::emit::bottom::problems::{ProblemsPanelState, ProblemsScope};
use crate::workbench_app::emit::overlays::lsp_popups::extra::{
    COMPLETION_FLIP_THRESHOLD_PX, POPUP_WINDOW_MARGIN_PX, compute_caret_popup_origin,
};
use crate::workbench_app::lsp_bridge::{
    LspBridge, RenamePreviewState, expand_snippet_placeholders,
};

/// Ensures fabricated hover documentation is absent from all production Rust sources.
#[test]
fn production_code_contains_no_placeholder_hover_documentation() {
    fn scan(path: &std::path::Path, needle: &str) {
        let entries = std::fs::read_dir(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        for entry in entries {
            let entry = entry.unwrap_or_else(|e| panic!("directory entry: {e}"));
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name == "tests") { continue; }
                scan(&path, needle);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("tests"))
            {
                let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
                assert!(!source.contains(needle), "placeholder found in {}", path.display());
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let needle = ["Symbol documentation ", "(offset"].concat();
    scan(&root.join("apps"), &needle);
    scan(&root.join("crates"), &needle);
}

#[test]
fn diagnostics_publish_rejects_stale_stamp_and_accepts_current() {
    let mut lsp = LspIntegration::new()
        .unwrap_or_else(|e| panic!("lsp init failed: {e}"));
    let buffer = TextBuffer::new("fn main() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let current = lsp
        .refresh_stamp(&buffer, 1)
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    let stale = lsp.session.analysis_stamp(
        current.document_id,
        current.revision.saturating_add(1),
        buffer.source_generation().raw(),
        1,
        1,
    );
    let uri = "file:///main.rs";
    let notif_stale = StampedDiagnostics {
        stamp: stale,
        params: DiagnosticsParams {
            uri: uri.to_string(),
            version: Some(buffer.revision().raw()),
            diagnostics: Vec::new(),
        },
    };
    assert_eq!(
        lsp.publish_diagnostics_checked(
            &notif_stale,
            uri,
            buffer.revision().raw(),
            "fn main() {}\n"
        ),
        Ok(false)
    );
    let notif_current = StampedDiagnostics {
        stamp: current,
        ..notif_stale
    };
    assert_eq!(
        lsp.publish_diagnostics_checked(
            &notif_current,
            uri,
            buffer.revision().raw(),
            "fn main() {}\n"
        ),
        Ok(true)
    );
    assert_eq!(lsp.diagnostic_counts(), (0, 0));
}

#[test]
fn real_channel_transport_handshake_and_document_lifecycle() {
    let (transport, peer) = ChannelTransport::pair();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_bg = Arc::clone(&seen);
    let server = thread::Builder::new()
        .name("mock-lsp-server".to_owned())
        .spawn(move || {
        while let Ok(Some(msg)) = peer.receive(Duration::from_millis(500)) {
            match msg {
                JsonRpcMessage::Request(req) => {
                    seen_bg.lock().unwrap_or_else(|e| e.into_inner()).push(req.method.clone());
                    let _ = if req.method == "initialize" {
                        peer.respond_initialize_utf16(req.id)
                    } else {
                        peer.respond_null(req.id)
                    };
                }
                JsonRpcMessage::Notification(notif) => {
                    let is_exit = notif.method == "exit";
                    seen_bg
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(notif.method);
                    if is_exit {
                        break;
                    }
                }
                _ => {}
            }
        }
        })
        .unwrap_or_else(|e| panic!("mock server spawn failed: {e}"));

    let mut lsp = LspIntegration::new()
        .unwrap_or_else(|e| panic!("lsp init failed: {e}"));
    lsp.attach_and_initialize("mock-lsp", Arc::new(transport), Some("file:///repo"))
        .unwrap_or_else(|e| panic!("handshake failed: {e}"));
    assert!(matches!(lsp.server_status(), LspServerStatus::Running(n) if n == "mock-lsp"));

    let mut buffer =
        TextBuffer::create("C:/repo/src/lib.rs", "fn a() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let _ = lsp
        .refresh_stamp(&buffer, 1)
        .unwrap_or_else(|e| panic!("didOpen refresh failed: {e}"));
    let len = buffer.len();
    buffer
        .apply_edit(
            kode_buffer::ByteOffset(0),
            kode_buffer::ByteOffset(len),
            "fn a() { let _x = 1; }\n",
        )
        .unwrap_or_else(|e| panic!("edit failed: {e}"));
    let _ = lsp
        .refresh_stamp(&buffer, 1)
        .unwrap_or_else(|e| panic!("didChange refresh failed: {e}"));
    lsp.sync_did_save(buffer.id().raw())
        .unwrap_or_else(|e| panic!("didSave failed: {e}"));
    lsp.invalidate_document_diagnostics(buffer.id().raw());
    lsp.stop_external_server();

    let _ = server.join();
    let methods = seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(
        methods,
        vec![
            "initialize",
            "initialized",
            "textDocument/didOpen",
            "textDocument/didChange",
            "textDocument/didSave",
            "textDocument/didClose",
            "shutdown",
            "exit",
        ]
    );
}

#[test]
fn six_way_diagnostics_fanout_consistency() {
    let mut lsp = LspIntegration::new()
        .unwrap_or_else(|e| panic!("lsp init failed: {e}"));
    let buffer = TextBuffer::create("C:/repo/src/main.rs", "fn main() {\n    let x = 1;\n}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let stamp = lsp
        .refresh_stamp(&buffer, 1)
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    let uri = sync::canonical_file_uri("C:/repo/src/main.rs");
    let notif = StampedDiagnostics {
        stamp,
        params: DiagnosticsParams::from_typed(
            uri.clone(),
            Some(buffer.revision().raw()),
            vec![
                DiagnosticInput {
                    range: LspRange {
                        start: LspPosition { line: 0, character: 3 },
                        end: LspPosition { line: 0, character: 7 },
                    },
                    severity: Some(1),
                    code: None,
                    source: None,
                    message: "type mismatch".to_owned(),
                },
                DiagnosticInput {
                    range: LspRange {
                        start: LspPosition { line: 1, character: 8 },
                        end: LspPosition { line: 1, character: 9 },
                    },
                    severity: Some(2),
                    code: None,
                    source: None,
                    message: "unused variable x".to_owned(),
                },
                DiagnosticInput {
                    range: LspRange {
                        start: LspPosition { line: 1, character: 4 },
                        end: LspPosition { line: 1, character: 7 },
                    },
                    severity: Some(2),
                    code: None,
                    source: None,
                    message: "dead binding".to_owned(),
                },
            ],
        ),
    };
    let source = buffer.read_text().unwrap_or_default();
    assert_eq!(
        lsp.publish_diagnostics_checked(&notif, &uri, buffer.revision().raw(), &source),
        Ok(true)
    );

    let snap = lsp.diagnostics_fanout();
    assert_eq!(snap.editor_squiggles.len(), 3);
    assert_eq!(snap.gutter_dots.get(&1), Some(&DiagnosticSeverityKind::Error));
    assert_eq!(snap.gutter_dots.get(&2), Some(&DiagnosticSeverityKind::Warning));
    assert_eq!(snap.ruler_marks.len(), 3);
    assert_eq!(
        snap.explorer_badges.get("C:/repo/src/main.rs"),
        Some(&DiagnosticSeverityKind::Error)
    );
    assert_eq!(
        snap.explorer_badges.get("C:/repo/src"),
        Some(&DiagnosticSeverityKind::Error)
    );
    assert_eq!(
        snap.explorer_badges.get("C:/repo"),
        Some(&DiagnosticSeverityKind::Error)
    );
    assert_eq!(snap.statusbar_errors, 1);
    assert_eq!(snap.statusbar_warnings, 2);
    assert_eq!(snap.problem_items.len(), 3);
}

#[test]
fn format_on_save_timeout_does_not_block_save() {
    assert_eq!(FORMAT_ON_SAVE_TIMEOUT, Duration::from_millis(2_000));
    let result = run_format_on_save_guarded(Duration::from_millis(40), || {
        thread::sleep(Duration::from_millis(200));
        Ok(Some("never".to_owned()))
    });
    assert_eq!(result, Ok(None));
}

#[test]
fn did_change_coalescer_100ms_and_500_edit_full_fallback() {
    let t0 = Instant::now();
    let mut coalescer = DidChangeCoalescer::default();
    for _ in 0..5 {
        coalescer.record_edit(t0);
    }
    assert_eq!(coalescer.poll_flush(t0 + Duration::from_millis(50)), None);
    assert_eq!(coalescer.poll_flush(t0 + DID_CHANGE_COALESCE), Some(false));

    for _ in 0..=FULL_SYNC_EDIT_THRESHOLD {
        coalescer.record_edit(t0);
    }
    assert_eq!(coalescer.poll_flush(t0 + DID_CHANGE_COALESCE), Some(true));
    coalescer.record_edit(t0);
    coalescer.clear();
    assert_eq!(coalescer.poll_flush(t0 + DID_CHANGE_COALESCE), None);
}

#[test]
fn hover_dwell_and_completion_dispatch_and_nav_history() {
    let mut bridge = LspBridge::new();
    assert_eq!(bridge.completion_requests_sent(), 0);
    bridge.request_completion(Vec::new());
    assert_eq!(bridge.completion_requests_sent(), 1);

    let t0 = Instant::now();
    bridge.schedule_hover_probe(
        HoverDwellKey {
            view_id: 1,
            doc_rev: 1,
            byte_offset: 42,
        },
        t0,
    );
    assert!(bridge.poll_hover_due(t0 + Duration::from_millis(100)).is_none());
    let fired = bridge.poll_hover_due(t0 + kode_lsp::HOVER_DWELL_DURATION);
    assert!(fired.is_some());
    assert!(bridge.active_hover().is_none());

    let a = NavLocation::new("a.rs", 1, 1);
    let b = NavLocation::new("b.rs", 10, 2);
    let c = NavLocation::new("c.rs", 20, 3);
    let d = NavLocation::new("d.rs", 30, 4);
    let _ = bridge.record_navigation_jump(a.clone(), b.clone());
    let _ = bridge.record_navigation_jump(b.clone(), c.clone());
    let _ = bridge.record_navigation_jump(c.clone(), d.clone());
    assert_eq!(bridge.navigate_back(d), Some(c.clone()));
    assert_eq!(bridge.navigate_back(c), Some(b.clone()));
    assert_eq!(bridge.navigate_back(b.clone()), Some(a.clone()));
    assert_eq!(bridge.navigate_forward(a), Some(b));
}

#[test]
fn rename_threshold_caret_flip_snippet_and_problems_filter() {
    assert!(!RenamePreviewState::should_open_dialog(1));
    assert!(RenamePreviewState::should_open_dialog(2));

    let vp = Size::new(Px(1000.0), Px(600.0));
    let popup = Size::new(Px(320.0), Px(180.0));
    // Caret near bottom (< 220px below): must flip above caret.
    let near_bottom = Point::new(Px(900.0), Px(500.0));
    let flipped = compute_caret_popup_origin(near_bottom, 20.0, popup, vp);
    assert!(flipped.y.0 < near_bottom.y.0);
    assert!(flipped.x.0 <= vp.width.0 - popup.width.0 - POPUP_WINDOW_MARGIN_PX + 0.01);

    // Caret with ample room below (>= 220px): opens below caret.
    let high = Point::new(Px(100.0), Px(100.0));
    let below_room = vp.height.0 - (high.y.0 + 20.0) - POPUP_WINDOW_MARGIN_PX;
    assert!(below_room >= COMPLETION_FLIP_THRESHOLD_PX);
    let normal = compute_caret_popup_origin(high, 20.0, popup, vp);
    assert!(normal.y.0 > high.y.0);

    let (expanded, tabstop) = expand_snippet_placeholders("fn($1, ${2:arg})");
    assert_eq!(expanded, "fn(, arg)");
    assert_eq!(tabstop, Some((3, 3)));

    let items = vec![
        ProblemItemView {
            path: "a.rs".to_owned(),
            line: 1,
            column: 1,
            is_error: true,
            severity: DiagnosticSeverityKind::Error,
            message: "expected u32".to_owned(),
            source: None,
            code: None,
        },
        ProblemItemView {
            path: "b.rs".to_owned(),
            line: 2,
            column: 1,
            is_error: false,
            severity: DiagnosticSeverityKind::Warning,
            message: "unused import".to_owned(),
            source: None,
            code: None,
        },
    ];
    let mut panel = ProblemsPanelState::new();
    panel.scope = ProblemsScope::Workspace;
    panel.show_warnings = false;
    let grouped = panel.group_items(&items);
    assert_eq!(grouped.len(), 1);
    assert!(grouped.contains_key("a.rs"));

    panel.show_warnings = true;
    panel.filter_text = "unused".to_owned();
    let filtered = panel.group_items(&items);
    assert_eq!(filtered.len(), 1);
    assert!(filtered.contains_key("b.rs"));
}
