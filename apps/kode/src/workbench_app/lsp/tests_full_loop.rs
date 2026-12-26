// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end deterministic Domain B LSP integration tests over [`MockLspServer`] (zero `serde_json`).

use std::path::PathBuf;
use std::time::Duration;

use kode_core::services::WorkspaceTrust;
use kode_lsp::{
    CRASH_BACKOFF_MS, CompletionEditItem, CompletionSuppressed, CrashDecision, DiscoveredServer,
    DiscoverySource, HubAcquireOutcome, InlayHintItem, InlayHintKind, LspDocumentSymbol, LspHub,
    LspLifecycleState, LspTransport, MockLspServer, TextEdit, Utf8Position, Utf8Range,
    expand_snippet_stops, hints_for_line,
};

use super::LspIntegration;
use crate::workbench_app::lsp_bridge::{LspBridge, RenamePreviewState};

fn make_item(label: &str, new_text: &str) -> CompletionEditItem {
    let range = Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 2))
        .unwrap_or_else(|e| panic!("range failed: {e:?}"));
    CompletionEditItem::with_primary_edit(label, TextEdit::new(range, new_text))
}

#[test]
fn mock_lsp_handshake_ranking_ime_isolation_and_snippets() {
    let (transport, mut server) = MockLspServer::start();
    let dyn_transport: std::sync::Arc<dyn LspTransport> = transport;

    let mut lsp = LspIntegration::new(WorkspaceTrust::Trusted).unwrap_or_else(|e| panic!("{e}"));
    lsp.attach_and_initialize("mock-lsp", dyn_transport, Some("file:///workspace"))
        .unwrap_or_else(|e| panic!("initialize failed: {e}"));
    assert!(matches!(lsp.status, super::LspServerStatus::Running(ref n) if n == "mock-lsp"));

    let mut bridge = LspBridge::new(WorkspaceTrust::Trusted);
    let items = vec![
        make_item("greet_loud", "greet_loud(${1:name})$0"),
        make_item("greet", "greet(${1:name})$0"),
        make_item("unrelated", "unrelated"),
    ];

    // Strict IME composition isolation suppresses completion opening.
    assert_eq!(
        bridge.request_ranked_completion(items.clone(), "greet", true),
        Err(CompletionSuppressed::ImeComposing)
    );
    assert!(!bridge.completion().is_open());

    // Exact match ranks ahead of longer prefix match; non-matching items are filtered.
    bridge
        .request_ranked_completion(items, "greet", false)
        .unwrap_or_else(|e| panic!("completion open failed: {e:?}"));
    assert!(bridge.completion().is_open());
    assert_eq!(bridge.completion().visible_items().len(), 2);
    assert_eq!(bridge.completion().visible_items()[0].label, "greet");

    let (expanded, stops) = expand_snippet_stops("greet(${1:name})$0");
    assert_eq!(expanded, "greet(name)");
    assert_eq!(stops.len(), 2);
    assert_eq!(stops[0].index, 1);
    assert_eq!(stops[1].index, 0);

    server.simulate_crash();
    lsp.stop_external_server();
    server.stop();
}

#[test]
fn inlay_hints_document_symbols_rename_preview_and_hub_crash_backoff() {
    let mut bridge = LspBridge::new(WorkspaceTrust::Trusted);
    let hints = vec![
        InlayHintItem {
            line: 2,
            col: 11,
            label: ": &str".to_owned(),
            kind: InlayHintKind::Type,
            padding_left: false,
            padding_right: false,
        },
        InlayHintItem {
            line: 5,
            col: 11,
            label: "name: ".to_owned(),
            kind: InlayHintKind::Parameter,
            padding_left: false,
            padding_right: true,
        },
    ];
    bridge.intel_mut().set_inlay_hints(1, hints.clone());
    assert_eq!(hints_for_line(&hints, 2)[0].label, ": &str");
    assert_eq!(bridge.intel().inlay_hints_for_line(5)[0].label, "name: ");

    bridge.intel_mut().set_document_symbols(
        2,
        vec![LspDocumentSymbol {
            name: "Greeter".to_owned(),
            kind: "struct".to_owned(),
            line: 1,
            col: 8,
            children: vec![LspDocumentSymbol {
                name: "greet".to_owned(),
                kind: "method".to_owned(),
                line: 3,
                col: 8,
                children: Vec::new(),
            }],
        }],
    );
    assert_eq!(bridge.intel().document_symbols[0].name, "Greeter");
    assert_eq!(bridge.intel().document_symbols[0].children[0].name, "greet");
    assert!(RenamePreviewState::should_open_dialog(2));
    assert!(!RenamePreviewState::should_open_dialog(1));

    let mut hub = LspHub::new();
    let root = PathBuf::from("/workspace");
    let server_desc = DiscoveredServer {
        server_name: "mock-lsp".to_owned(),
        languages: vec!["rust".to_owned()],
        resolved_path: PathBuf::from("/bin/mock-lsp"),
        args: Vec::new(),
        source: DiscoverySource::PathLookup,
    };
    let key = match hub.acquire_with_trust(&server_desc, &root, WorkspaceTrust::Trusted, "", "") {
        HubAcquireOutcome::Acquired(k) => k,
        HubAcquireOutcome::NeedsConsent(prompt) => {
            hub.trust_gate_mut().grant_consent(&prompt);
            match hub.acquire_with_trust(&server_desc, &root, WorkspaceTrust::Trusted, "", "") {
                HubAcquireOutcome::Acquired(k) => k,
                other => panic!("expected acquired after consent, got {other:?}"),
            }
        }
        other => panic!("expected trusted mock-lsp acquire, got {other:?}"),
    };
    for (idx, expected_ms) in CRASH_BACKOFF_MS.iter().enumerate() {
        assert_eq!(
            hub.record_crash(&key),
            CrashDecision::RetryAfter {
                attempt: idx + 1,
                delay: Duration::from_millis(*expected_ms),
            }
        );
    }
    assert_eq!(hub.record_crash(&key), CrashDecision::Exhausted);
    assert!(matches!(
        hub.entry(&key).map(|e| &e.state),
        Some(LspLifecycleState::Failed { .. })
    ));
}

#[test]
fn real_ops_trust_gate_uri_roundtrip_and_non_mutating_rename_preview() {
    use super::real_ops::{PendingRenamePlan, uri_to_display_path, utf8_pos_from_1based};

    let mut untrusted = LspIntegration::new(WorkspaceTrust::Untrusted).unwrap_or_else(|e| panic!("{e}"));
    let err = untrusted
        .start_external_server_in_dir("rust-analyzer", &[], None)
        .err()
        .unwrap_or_default();
    assert!(err.contains("trust"), "expected trust gate error, got: {err}");
    assert!(!untrusted.is_external_running());

    let pos = utf8_pos_from_1based("let s = \"你好\";\n", 1, 11);
    assert_eq!(pos.line(), 0);
    assert_eq!(pos.character(), 12);

    let decoded = uri_to_display_path("file:///c%3A/work%20dir/main.rs");
    assert!(decoded.ends_with("work dir/main.rs"), "unexpected path: {decoded}");
    assert_eq!(
        super::sync::canonical_file_uri(r"\\?\c:\work\src\lib.rs"),
        "file:///C:/work/src/lib.rs"
    );
    assert_eq!(
        super::sync::canonical_file_uri("//?/c:/work/src/lib.rs"),
        "file:///C:/work/src/lib.rs"
    );

    let range = Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 3))
        .unwrap_or_else(|e| panic!("range failed: {e:?}"));
    let plan = PendingRenamePlan {
        files: vec![("src/main.rs".to_owned(), vec![TextEdit::new(range, "sum")])],
    };
    let mut bridge = LspBridge::new(WorkspaceTrust::Trusted);
    bridge.open_rename_preview("add".to_owned(), "sum".to_owned(), plan);
    assert!(bridge.rename_preview().open);
    assert_eq!(bridge.rename_preview().files, vec![("src/main.rs".to_owned(), 1)]);

    // Cancelling/closing popups discards pending rename edits cleanly.
    bridge.close_popups();
    assert!(!bridge.rename_preview().open);
    assert!(bridge.intel_mut().take_pending_rename().is_none());
}

#[test]
fn hover_markdown_blocks_and_nonblocking_intel_poll() {
    let mut bridge = LspBridge::new(WorkspaceTrust::Trusted);
    bridge.trigger_quick_doc(
        "```rust\npub fn add(left: i32, right: i32) -> i32\n```\n\nAdds two integers.".to_owned(),
        10,
        2,
    );
    let hover = bridge
        .active_hover()
        .unwrap_or_else(|| panic!("expected active hover popup"));
    assert_eq!(hover.card.blocks.len(), 2);
    assert!(matches!(
        &hover.card.blocks[0],
        kode_lsp::HoverBlock::CodeBlock { language: Some(l), code }
            if l == "rust" && code.contains("pub fn add")
    ));
    assert!(matches!(
        &hover.card.blocks[1],
        kode_lsp::HoverBlock::TextLine(t) if t == "Adds two integers."
    ));

    let mut lsp = LspIntegration::new(WorkspaceTrust::Trusted).unwrap_or_else(|e| panic!("{e}"));
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(super::intel_worker::IntelBatch {
        rev: 3,
        hints: vec![InlayHintItem {
            line: 2,
            col: 15,
            label: ": i32".to_owned(),
            kind: InlayHintKind::Type,
            padding_left: false,
            padding_right: false,
        }],
        symbols: Vec::new(),
    });
    lsp.pending_intel = Some(rx);
    let batch = lsp
        .poll_intel_batch()
        .unwrap_or_else(|| panic!("expected queued intel batch"));
    assert_eq!(batch.rev, 3);
    assert_eq!(batch.hints.len(), 1);
    assert!(lsp.poll_intel_batch().is_none());
}

#[test]
fn friendly_lsp_error_formatting_and_palette_commands() {
    use super::real_ops::format_lsp_error;
    let msg = format_lsp_error(&kode_lsp::LspError::ServerResponse {
        code: -32602,
        message: "invalid parameters".to_owned(),
        data: None,
    });
    assert_eq!(msg, "invalid parameters");
    assert!(!msg.contains("ServerResponse"));

    let timeout = format_lsp_error(&kode_lsp::LspError::Timeout);
    assert!(!timeout.contains("Timeout") || timeout.contains("timed out"));

    let cmds = crate::workbench_app::quick_open::commands_catalog::resolved_commands();
    for id in [
        "lsp.goto_definition",
        "lsp.completion",
        "lsp.hover",
        "lsp.references",
        "lsp.rename_preview",
        "lsp.format_document",
        "lsp.code_actions",
        "lsp.workspace_symbols",
        "lsp.signature_help",
        "editor.find",
    ] {
        assert!(cmds.iter().any(|c| c.id == id), "missing palette command: {id}");
    }
}

#[test]
fn wp_p7_3b_signature_param_highlight_format_on_save_and_popup_lifecycles() {
    use super::real_ops::{CodeActionEntry, WorkspaceSymbolEntry, format_on_save_enabled};
    use crate::workbench_app::lsp_bridge::intelligence::split_signature_active_param;

    let (p0, a0, s0) = split_signature_active_param("fn map<T, U>(items: Vec<T>, f: Fn(T) -> U)", 0);
    assert_eq!(p0, "fn map<T, U>(");
    assert_eq!(a0, "items: Vec<T>");
    assert_eq!(s0, ", f: Fn(T) -> U)");

    let (p1, a1, s1) = split_signature_active_param("fn add(left: i32, right: i32) -> i32", 1);
    assert_eq!(p1, "fn add(left: i32, ");
    assert_eq!(a1, "right: i32");
    assert_eq!(s1, ") -> i32");

    let (p2, a2, s2) = split_signature_active_param("fn add(left: i32) -> i32", 5);
    assert_eq!(p2, "fn add(left: i32) -> i32");
    assert_eq!(a2, "");
    assert_eq!(s2, "");

    assert!(format_on_save_enabled("{\n  // comment\n  \"editor.formatOnSave\": true\n}"));
    assert!(!format_on_save_enabled("{ \"editor.formatOnSave\": false }"));
    assert!(!format_on_save_enabled("{}"));
    assert!(!format_on_save_enabled("not jsonc"));

    let mut bridge = LspBridge::new(WorkspaceTrust::Trusted);
    bridge.intel_mut().open_code_actions(vec![CodeActionEntry {
        title: "Import std::fmt".to_owned(),
        kind: Some("quickfix".to_owned()),
        plan: None,
    }]);
    assert!(bridge.intel().code_actions.open);
    assert_eq!(bridge.intel().code_actions.items.len(), 1);

    bridge.intel_mut().open_workspace_symbols(
        "add".to_owned(),
        vec![WorkspaceSymbolEntry {
            name: "add".to_owned(),
            kind_label: "fn",
            path: "src/lib.rs".to_owned(),
            line: 1,
            col: 1,
        }],
    );
    assert!(bridge.intel().workspace_symbols.open);
    bridge.close_popups();
    assert!(!bridge.intel().code_actions.open);
    assert!(!bridge.intel().workspace_symbols.open);

    use crate::workbench_app::emit::overlays::lsp_popups::extra::format_rename_preview_path;
    assert_eq!(
        format_rename_preview_path(
            r"\\?\c:\Users\dev\AppData\Local\Temp\p72e-ra-crate\src\lib.rs",
            r"C:\Users\dev\AppData\Local\Temp\p72e-ra-crate",
            38,
        ),
        "src/lib.rs"
    );
    let elided = format_rename_preview_path(
        "C:/very/deep/nested/directory/structure/outside/workspace/module/main.rs",
        "C:/other/root",
        28,
    );
    assert!(elided.starts_with("..."), "expected leading ellipsis: {elided}");
    assert!(elided.ends_with("module/main.rs"), "expected filename tail: {elided}");
    assert!(elided.chars().count() <= 28, "expected <= 28 chars: {elided}");
    // Multi-byte UTF-8 boundary check: must not panic on non-ASCII paths.
    let utf8_out = format_rename_preview_path("C:/测试/目录/文件名非常长的一段路径/lib.rs", "C:/测试/短", 24);
    assert!(utf8_out.chars().count() <= 24);

    // Peek popup must anchor near the editor caret, never at top-left (0, 0).
    let peek_origin = crate::workbench_app::emit::overlays::lsp_popups::extra::compute_caret_popup_origin(
        kpui::prelude::Point::new(kpui::prelude::Px(360.0), kpui::prelude::Px(220.0)),
        18.0,
        kpui::prelude::Size::new(kpui::prelude::Px(420.0), kpui::prelude::Px(260.0)),
        kpui::prelude::Size::new(kpui::prelude::Px(1280.0), kpui::prelude::Px(820.0)),
    );
    assert!(peek_origin.x.0 >= 300.0, "peek x anchored too far left: {}", peek_origin.x.0);
    assert!(peek_origin.y.0 >= 100.0, "peek y anchored too far top: {}", peek_origin.y.0);
}

struct AllLspPopupsApp(crate::workbench_app::WorkbenchApp);

impl kpui::prelude::Application for AllLspPopupsApp {
    type State = kpui::prelude::ValueState<crate::workbench_app::WorkbenchState>;
    type Message = crate::workbench_app::WorkbenchMsg;
    type Routes = crate::workbench_app::WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        use super::real_ops::{CodeActionEntry, PendingRenamePlan, WorkspaceSymbolEntry};
        let mut state = self.0.initial_state();
        state.0.shell.settings.v5.render_backend = "gpu".to_owned();
        state.0.shell.settings.v5.cli_render_backend = true;
        assert!(!state.0.shell.settings.v5.has_modified_values());
        state.0.shell.settings.v5.cli_render_backend = false;
        assert!(state.0.shell.settings.v5.has_modified_values());
        state.0.shell.settings.v5.render_backend = "auto".to_owned();
        state.0.lsp_bridge.open_peek("References".to_owned(), vec![kode_lsp::NavLocation { path: "src/lib.rs".to_owned(), line: 1, col: 8 }]);
        state.0.lsp_bridge.open_signature_help(vec!["fn add(left: i32, right: i32) -> i32".to_owned()], 1);
        state.0.lsp_bridge.intel_mut().open_code_actions(vec![CodeActionEntry { title: "Fix".to_owned(), kind: Some("quickfix".to_owned()), plan: None }]);
        state.0.lsp_bridge.intel_mut().open_workspace_symbols("add".to_owned(), vec![WorkspaceSymbolEntry { name: "add".to_owned(), kind_label: "fn", path: "src/lib.rs".to_owned(), line: 1, col: 1 }]);
        state.0.lsp_bridge.open_rename_preview("total".to_owned(), "sum".to_owned(), PendingRenamePlan::default());
        state
    }

    fn register(&mut self, setup: &mut kpui::prelude::AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.0.register(setup)
    }

    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: kpui::prelude::ScopeId, writer: &mut kpui::prelude::SlotWriter) {
        self.0.emit(state, routes, scope, writer);
    }

    fn reducer() -> fn(&mut Self::State, Self::Message, &mut kpui::prelude::Tx) -> Result<(), kpui::prelude::ReduceError> {
        crate::workbench_app::WorkbenchApp::reducer()
    }
}

#[test]
fn all_lsp_popups_emit_without_duplicate_layout_override_and_cli_backend_stays_clean() {
    use kpui::prelude::{AppRuntime, HeadlessHost, Px, Size, WindowId};

    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or_else(|e| panic!("controller init failed: {e}")),
    ));
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(13.0);
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let app = AllLspPopupsApp(
        crate::workbench_app::WorkbenchApp::new(controller, &settings).with_host_context(
            viewport,
            crate::workbench_app::ViewportShare::new(std::cell::Cell::new(viewport)),
            WindowId::INVALID,
        ),
    );
    let mut runtime = AppRuntime::new(app, HeadlessHost::new(viewport))
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let rebuilt = runtime.rebuild_frame();
    assert!(
        rebuilt.is_ok(),
        "rendering all LSP popups must succeed without DuplicateLayoutOverride: {rebuilt:?}"
    );
}

#[test]
fn escape_dismisses_signature_help_and_peek_height_scales_compactly() {
    use crate::workbench_app::emit::overlays::lsp_popups::extra::peek_card_height;
    use crate::workbench_app::input::diff_lsp_events::dismiss_top_w9_overlay;
    use crate::workbench_app::messages::WorkbenchState;
    use kpui::prelude::WindowId;

    assert!((peek_card_height(1) - 86.0).abs() < 0.01);
    assert!((peek_card_height(2) - 114.0).abs() < 0.01);
    assert!((peek_card_height(20) - 254.0).abs() < 0.01);

    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or_else(|e| panic!("controller init failed: {e}")),
    ));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state
        .lsp_bridge
        .open_signature_help(vec!["fn add(a: i32, b: i32)".to_owned()], 0);
    assert!(state.lsp_bridge.signature_help().open);
    assert!(dismiss_top_w9_overlay(&mut state));
    assert!(!state.lsp_bridge.signature_help().open);
}
