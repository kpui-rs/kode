// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Wave 16 regression tests for async `Ctrl+Q` / mouse LSP hover, overlay invalidation, and a11y.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kode_lsp::{ChannelPeer, ChannelTransport, HoverBlock, JsonRpcMessage};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Point, Px, ReduceError, ScopeId,
    SemanticRole, Size, SlotWriter, Tx, ValueState, WindowId,
};

use super::super::KodeWorkbench;
use crate::workbench_app::chrome::{self, ThemeStyleSets};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::overlays::lsp_popups::hover::{
    emit_hover_card, format_hover_a11y_text,
};
use crate::workbench_app::emit::overlays::lsp_popups::hover_card_rect;
use crate::workbench_app::input::diff_lsp_events::{async_aux, handle_show_hover};
use crate::workbench_app::lsp_bridge::HoverAnchor;
use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::model::WorkbenchView;
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::DrawerMode;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);
const WAIT: Duration = Duration::from_secs(2);

/// Creates a unique temp Cargo-like workspace with `src/main.rs` calling `compute_value`.
fn temp_workspace() -> (PathBuf, WorkbenchState) {
    let root = std::env::temp_dir().join(format!(
        "kode-w16-hover-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let main_rs = "use demo::compute_value;\n\nfn main() {\n    let unused_var = 42;\n    let ans = compute_value(2, 3);\n    println!(\"{ans}\");\n}\n";
    std::fs::write(src.join("main.rs"), main_rs).unwrap_or_else(|e| panic!("write main: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("workbench: {e}"));
    controller
        .open_file("src/main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    (root, state)
}

/// Attaches a background mock JSON-RPC server replying to `textDocument/hover` with `reply_json`.
fn attach_mock_hover_server(state: &WorkbenchState, reply_json: &'static str) -> std::thread::JoinHandle<()> {
    let (transport, peer) = ChannelTransport::pair();
    let handle = std::thread::Builder::new()
        .name("kode-w16-mock-lsp".to_owned())
        .spawn(move || serve_hover(&peer, reply_json))
        .unwrap_or_else(|e| panic!("spawn mock lsp: {e}"));
    let mut controller = state.controller.borrow_mut();
    controller
        .lsp
        .attach_and_initialize("mock-ra", Arc::new(transport), Some("file:///workspace"))
        .unwrap_or_else(|e| panic!("init mock lsp: {e}"));
    controller.lsp.mark_test_transport_running();
    controller.sync_active_doc_to_lsp();
    handle
}

/// Minimal peer loop handling `initialize`, one `textDocument/hover`, and clean shutdown.
fn serve_hover(peer: &ChannelPeer, reply_json: &str) {
    let deadline = std::time::Instant::now() + WAIT;
    while std::time::Instant::now() < deadline {
        let Ok(Some(msg)) = peer.receive(Duration::from_millis(50)) else {
            continue;
        };
        match msg {
            JsonRpcMessage::Request(req) if req.method == "initialize" => {
                let _ = peer.respond_initialize_utf16(req.id);
            }
            JsonRpcMessage::Request(req) if req.method == "textDocument/hover" => {
                let id_num = req.id.request_id().map_or(0, |id| id.raw());
                let body = format!(
                    r#"{{"jsonrpc":"2.0","id":{id_num},"result":{reply_json}}}"#
                );
                let _ = peer.send_raw_body(body.into_bytes());
            }
            JsonRpcMessage::Request(req) if req.method == "shutdown" => {
                let _ = peer.respond_null(req.id);
            }
            JsonRpcMessage::Notification(n) if n.method == "exit" => break,
            _ => {}
        }
    }
}

/// Polls `async_aux::poll` until a response arrives or timeout expires.
fn wait_for_aux_poll(state: &mut WorkbenchState) -> bool {
    let deadline = std::time::Instant::now() + WAIT;
    while std::time::Instant::now() < deadline {
        if async_aux::poll(state) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// Places the caret inside `compute_value` on line 5 (`let ans = compute_value(2, 3);`).
fn move_caret_to_compute_value(state: &WorkbenchState) {
    let mut controller = state.controller.borrow_mut();
    let source = controller
        .active_document_snapshot()
        .map(|(s, _)| s)
        .unwrap_or_default();
    let offset = source
        .find("compute_value(2, 3)")
        .unwrap_or_else(|| panic!("call site missing")) as u64;
    controller.set_active_cursor_offset(offset + 4);
}

#[test]
fn ctrl_q_renders_real_async_markdown_hover_and_invalidates_overlay() {
    let (root, mut state) = temp_workspace();
    move_caret_to_compute_value(&state);
    let reply = r#"{"contents":{"kind":"markdown","value":"```rust\npub fn compute_value(a: i32, b: i32) -> i32\n```\n\n---\n\nAdds two integers and doubles the result."}}"#;
    let server = attach_mock_hover_server(&state, reply);

    assert!(handle_show_hover(&mut state));
    // Must NOT eagerly flash the raw source-line fallback while live LSP hover is in flight.
    assert!(
        state.lsp_bridge.active_hover().is_none(),
        "Ctrl+Q must wait for live LSP response instead of showing fallback immediately"
    );

    let before = ImpactSnapshot::capture(&state);
    assert!(wait_for_aux_poll(&mut state), "expected async hover response");
    let after = ImpactSnapshot::capture(&state);

    let delta = diff_impact_snapshots(&before, &after);
    assert_ne!(before.overlay_sig, after.overlay_sig);
    assert!(delta.contains(RegionMask::OVERLAY));

    let hover = state
        .lsp_bridge
        .active_hover()
        .unwrap_or_else(|| panic!("hover popup missing"));
    assert_eq!(hover.anchor, HoverAnchor::Caret);
    assert_eq!(hover.card.blocks.len(), 2);
    assert!(matches!(
        &hover.card.blocks[0],
        HoverBlock::CodeBlock { language: Some(lang), code }
            if lang == "rust" && code == "pub fn compute_value(a: i32, b: i32) -> i32"
    ));
    assert!(matches!(
        &hover.card.blocks[1],
        HoverBlock::TextLine(line) if line == "Adds two integers and doubles the result."
    ));
    let a11y = format_hover_a11y_text(&hover.card.blocks);
    assert!(!a11y.contains("```"));
    assert!(!a11y.contains("---"));
    assert!(a11y.contains("pub fn compute_value(a: i32, b: i32) -> i32"));
    assert!(a11y.contains("Adds two integers and doubles the result."));
    assert!(!a11y.contains("let ans = compute_value"));

    // Replacing an ALREADY-open hover card must still bump overlay_sig and invalidate OVERLAY.
    let before_replace = ImpactSnapshot::capture(&state);
    state
        .lsp_bridge
        .trigger_quick_doc("```rust\nfn updated() -> u8\n```".to_owned(), 0, 0);
    let after_replace = ImpactSnapshot::capture(&state);
    assert_ne!(before_replace.overlay_sig, after_replace.overlay_sig);
    assert!(diff_impact_snapshots(&before_replace, &after_replace).contains(RegionMask::OVERLAY));

    // Scrolling the hover card must also invalidate OVERLAY.
    state.lsp_bridge.trigger_quick_doc(
        "line 1\nline 2\nline 3\nline 4".to_owned(),
        0,
        0,
    );
    let before_scroll = ImpactSnapshot::capture(&state);
    assert!(state.lsp_bridge.scroll_hover_blocks(18.0));
    let after_scroll = ImpactSnapshot::capture(&state);
    assert_ne!(before_scroll.overlay_sig, after_scroll.overlay_sig);
    assert!(diff_impact_snapshots(&before_scroll, &after_scroll).contains(RegionMask::OVERLAY));

    state.controller.borrow_mut().lsp.stop_external_server();
    let _ = server.join();
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn ctrl_q_falls_back_gracefully_when_lsp_off_or_returns_null() {
    let (root, mut state) = temp_workspace();
    move_caret_to_compute_value(&state);

    // Case 1: LSP off / unavailable -> immediate non-panicking source-line fallback.
    assert!(handle_show_hover(&mut state));
    let off_hover = state
        .lsp_bridge
        .active_hover()
        .unwrap_or_else(|| panic!("expected local fallback when LSP is off"));
    let off_text = format_hover_a11y_text(&off_hover.card.blocks);
    assert!(off_text.contains("compute_value"));

    // Case 2: Active LSP server genuinely returns `null` -> graceful fallback + overlay invalidate.
    let server = attach_mock_hover_server(&state, "null");
    assert!(handle_show_hover(&mut state));
    let before = ImpactSnapshot::capture(&state);
    assert!(wait_for_aux_poll(&mut state), "expected null hover completion");
    let after = ImpactSnapshot::capture(&state);
    assert!(diff_impact_snapshots(&before, &after).contains(RegionMask::OVERLAY));
    let null_hover = state
        .lsp_bridge
        .active_hover()
        .unwrap_or_else(|| panic!("expected fallback after null LSP hover"));
    assert!(format_hover_a11y_text(&null_hover.card.blocks).contains("compute_value"));

    state.controller.borrow_mut().lsp.stop_external_server();
    let _ = server.join();
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}

type CapturedHover = Rc<RefCell<Option<(SemanticRole, String, String, usize)>>>;

struct HoverEmitHarness {
    controller: Rc<RefCell<KodeWorkbench>>,
    styles: Option<ThemeStyleSets>,
    blocks: Vec<HoverBlock>,
    anchor: Point<Px>,
    captured: CapturedHover,
}

impl Application for HoverEmitHarness {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        ValueState(WorkbenchState::new(
            Rc::clone(&self.controller),
            WindowId::INVALID,
        ))
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.styles = Some(chrome::register_styles(setup, Px(13.0))?);
        WorkbenchRoutes::register(setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        _scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        let Some(sets) = self.styles.as_ref() else {
            return;
        };
        let styles = sets.get_preset_with_ui_font(
            crate::theme::KodeThemeId::KodeDark,
            state.0.shell.settings.v5.ui_font_size,
        );
        let editor_font_tier = sets.editor_font_tier_preset(
            crate::theme::KodeThemeId::KodeDark,
            state.0.shell.settings.font_size,
        );
        let ctx = RenderContext {
            styles: &styles,
            editor_font_tier,
            routes,
            view: &WorkbenchView::empty_adapter(),
            shell: &state.0.shell,
            paths: state.0.paths.as_ref(),
            viewport: Size::new(Px(800.0), Px(600.0)),
            drawer: DrawerMode::Hidden,
            diff_toolbar: false,
            left_visible: false,
            right_visible: false,
            has_commit_changes: false,
            notice: None,
            tab_spaces: 4,
            editor_selection: None,
            editor_bracket_pair: None,
            editor_find_matches: &[],
            editor_active_find: None,
            terminal_selection: None,
            recent_workspaces: &[],
            workspace_root: "",
            split_secondary: None,
            lsp_bridge: None,
            w10: None,
            ime_composition: None,
            diagnostics_fanout: None,
            lsp_manager_snapshot: None,
            formatter_snapshot: None,
            plugin_snapshot: None,
            missing_on_disk_views: &[],
        };
        let mut probe_writer = SlotWriter::for_registry(routes.command.bind(0).registry_id());
        emit_hover_card(
            &mut probe_writer,
            &ctx,
            &styles.lsp_popups,
            &self.blocks,
            self.anchor,
            routes.lsp_w9.close_popups.bind(0),
        );
        let chunk = probe_writer
            .finish()
            .unwrap_or_else(|e| panic!("hover chunk: {e:?}"));
        let card_key = NodeKey::from_str("kode/lsp/hover/card");
        if let Some(idx) = chunk.slots().iter().position(|slot| slot.key == card_key)
            && let Some((role, name, value, _)) = chunk.payloads().a11y_meta_for_slot(idx as u32)
        {
            *self.captured.borrow_mut() =
                Some((role, name.to_owned(), value.unwrap_or("").to_owned(), chunk.slots().len()));
        }
        emit_hover_card(
            writer,
            &ctx,
            &styles.lsp_popups,
            &self.blocks,
            self.anchor,
            routes.lsp_w9.close_popups.bind(0),
        );
    }

    fn reducer() -> fn(&mut Self::State, Self::Message, &mut Tx) -> Result<(), ReduceError> {
        |_, _, _| Ok(())
    }
}

#[test]
fn hover_card_emits_tooltip_a11y_and_clamps_inside_viewport() {
    let (root, state) = temp_workspace();
    let blocks = vec![
        HoverBlock::CodeBlock {
            language: Some("rust".to_owned()),
            code: "pub fn compute_value(a: i32, b: i32) -> i32".to_owned(),
        },
        HoverBlock::TextLine(
            "Adds two integers and doubles the result even when the doc comment is very long and wraps cleanly across multiple rows.".to_owned(),
        ),
    ];
    let captured = Rc::new(RefCell::new(None));
    let app = HoverEmitHarness {
        controller: Rc::clone(&state.controller),
        styles: None,
        blocks,
        anchor: Point::new(Px(790.0), Px(590.0)),
        captured: Rc::clone(&captured),
    };
    let mut runtime = AppRuntime::new(app, HeadlessHost::new(Size::new(Px(800.0), Px(600.0))))
        .unwrap_or_else(|e| panic!("runtime: {e}"));
    let _ = runtime
        .create_scope()
        .unwrap_or_else(|e| panic!("create_scope: {e:?}"));
    let _ = runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild: {e}"));

    let (role, name, val, slot_count) = captured
        .borrow()
        .clone()
        .unwrap_or_else(|| panic!("hover card a11y missing"));
    assert_eq!(role, SemanticRole::Tooltip);
    assert!(name.contains("pub fn compute_value(a: i32, b: i32) -> i32"));
    assert!(name.contains("Adds two integers and doubles the result"));
    assert!(!name.contains("```"));
    assert_eq!(val, name);
    // Scrim + card + code container + code text + >=3 wrapped prose rows.
    assert!(slot_count >= 7, "expected wrapped prose rows, got {slot_count} slots");

    let rect = hover_card_rect(
        Point::new(Px(790.0), Px(590.0)),
        Size::new(Px(800.0), Px(600.0)),
        1.0,
    );
    assert!(rect.origin.x.0 >= 0.0);
    assert!(rect.origin.y.0 >= 0.0);
    assert!(rect.origin.x.0 + rect.size.width.0 <= 800.0);
    assert!(rect.origin.y.0 + rect.size.height.0 <= 600.0);

    drop(runtime);
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}
