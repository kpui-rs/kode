// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Unit tests for AST-backed local/workspace Go-to-Definition, LSP precedence, and nav history.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_lsp::{ChannelPeer, ChannelTransport, JsonRpcMessage};
use kpui::prelude::{Point, Px, WindowId};

use super::resolve_local_definitions;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::diff_lsp_events::{async_navigation, handle_go_to_definition};
use crate::workbench_app::input::editor::pointer::session::{
    PointerModKeys, try_p7_primary_down,
};
use crate::workbench_app::input::editor::pointer::{EditorPointerTarget, PointerSelectionState};
use crate::workbench_app::input::tabs::nav;
use crate::workbench_app::messages::WorkbenchState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);
const WAIT: Duration = Duration::from_secs(2);

/// Creates a unique canonical temporary workspace directory for test isolation.
fn temp_workspace(tag: &str) -> PathBuf {
    let raw = std::env::temp_dir().join(format!(
        "kode-local-def-{tag}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&raw);
    std::fs::create_dir_all(&raw).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    std::fs::canonicalize(&raw).unwrap_or(raw)
}

/// Builds a headless `WorkbenchState` rooted at `root` with `file` opened.
fn open_state(root: &Path, file: &str) -> WorkbenchState {
    let mut wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("workbench init: {e}"));
    wb.open_file(file)
        .unwrap_or_else(|e| panic!("open {file}: {e}"));
    WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID)
}

/// Formats a canonical host path as a valid `file:///` URI on Windows and Unix.
fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let stripped = raw.strip_prefix("//?/").unwrap_or(&raw);
    format!("file:///{}", stripped.trim_start_matches('/'))
}

/// Spawns a deterministic mock LSP server advertising `definitionProvider: true`.
fn attach_mock_def_server(
    state: &WorkbenchState,
    root: &Path,
    def_reply_json: String,
) -> std::thread::JoinHandle<()> {
    let (transport, peer) = ChannelTransport::pair();
    let root_uri = path_to_file_uri(root);
    let handle = std::thread::Builder::new()
        .name("kode-local-def-mock-lsp".to_owned())
        .spawn(move || serve_definition(&peer, &def_reply_json))
        .unwrap_or_else(|e| panic!("spawn mock lsp: {e}"));
    let mut controller = state.controller.borrow_mut();
    controller
        .attach_mock_lsp_for_test("mock-def", Arc::new(transport), Some(&root_uri))
        .unwrap_or_else(|e| panic!("attach mock lsp: {e}"));
    controller.sync_active_doc_to_lsp();
    handle
}

/// Serves `initialize` (with `definitionProvider: true`), one `textDocument/definition`, and exit.
fn serve_definition(peer: &ChannelPeer, reply_json: &str) {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let Ok(Some(msg)) = peer.receive(Duration::from_millis(50)) else {
            continue;
        };
        match msg {
            JsonRpcMessage::Request(req) if req.method == "initialize" => {
                let id_num = req.id.request_id().map_or(0, |id| id.raw());
                let body = format!(
                    r#"{{"jsonrpc":"2.0","id":{id_num},"result":{{"capabilities":{{"definitionProvider":true,"positionEncoding":"utf-16"}}}}}}"#
                );
                let _ = peer.send_raw_body(body.into_bytes());
            }
            JsonRpcMessage::Request(req) if req.method == "textDocument/definition" => {
                let id_num = req.id.request_id().map_or(0, |id| id.raw());
                let body =
                    format!(r#"{{"jsonrpc":"2.0","id":{id_num},"result":{reply_json}}}"#);
                let _ = peer.send_raw_body(body.into_bytes());
            }
            JsonRpcMessage::Request(req) if req.method == "shutdown" => {
                let id_num = req.id.request_id().map_or(0, |id| id.raw());
                let body = format!(r#"{{"jsonrpc":"2.0","id":{id_num},"result":null}}"#);
                let _ = peer.send_raw_body(body.into_bytes());
            }
            JsonRpcMessage::Notification(note) if note.method == "exit" => return,
            _ => {}
        }
    }
}

/// Polls async navigation completions until a result arrives or timeout expires.
fn wait_for_navigation(state: &mut WorkbenchState) -> bool {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if async_navigation::poll_interactions(state) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// Same-file resolution finds `fn`, prefers `struct` over `impl`, finds `impl` methods, and `static`.
#[test]
fn same_file_resolves_fn_struct_impl_method_and_static() {
    let root = temp_workspace("same-file");
    let source = concat!(
        "pub static GLOBAL_LIMIT: usize = 64;\n",       // line 1
        "struct Widget {\n",                            // line 2
        "    value: usize,\n",                          // line 3
        "}\n",                                          // line 4
        "impl Widget {\n",                              // line 5
        "    fn compute(&self) -> usize {\n",           // line 6
        "        self.value + GLOBAL_LIMIT\n",          // line 7
        "    }\n",                                      // line 8
        "}\n",                                          // line 9
        "fn helper() -> usize {\n",                     // line 10
        "    let w = Widget { value: 1 };\n",           // line 11
        "    w.compute()\n",                            // line 12
        "}\n",                                          // line 13
        "fn caller() -> usize { helper() }\n",          // line 14
    );
    std::fs::write(root.join("lib.rs"), source).unwrap_or_else(|e| panic!("write: {e}"));

    // Call site `helper()` on line 14 -> `fn helper()` on line 10.
    let col_helper = source.lines().nth(13).unwrap_or("").find("helper").unwrap_or(0) as u64 + 1;
    let hits = resolve_local_definitions(&root, "lib.rs", source, 14, col_helper);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location.path, "lib.rs");
    assert_eq!(hits[0].location.line, 10);

    // Type usage `Widget` on line 11 -> `struct Widget` (line 2), NOT `impl Widget` (line 5).
    let col_widget = source.lines().nth(10).unwrap_or("").find("Widget").unwrap_or(0) as u64 + 1;
    let hits = resolve_local_definitions(&root, "lib.rs", source, 11, col_widget);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location.line, 2);

    // Method call `w.compute()` on line 12 -> `fn compute` (line 6) inside `impl Widget`.
    let col_compute = source.lines().nth(11).unwrap_or("").find("compute").unwrap_or(0) as u64 + 1;
    let hits = resolve_local_definitions(&root, "lib.rs", source, 12, col_compute);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location.line, 6);

    // Static reference `GLOBAL_LIMIT` on line 7 -> `pub static GLOBAL_LIMIT` (line 1).
    let col_static = source
        .lines()
        .nth(6)
        .unwrap_or("")
        .find("GLOBAL_LIMIT")
        .unwrap_or(0) as u64
        + 1;
    let hits = resolve_local_definitions(&root, "lib.rs", source, 7, col_static);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location.line, 1);

    // Standing directly on the only declaration `fn helper` returns empty (no self-jump).
    let decl_col = source.lines().nth(9).unwrap_or("").find("helper").unwrap_or(0) as u64 + 1;
    assert!(resolve_local_definitions(&root, "lib.rs", source, 10, decl_col).is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

/// Workspace fallback respects `.gitignore`, prunes `target/` and `node_modules/`, and matches language.
#[test]
fn workspace_fallback_respects_gitignore_and_skips_build_dirs() {
    let root = temp_workspace("workspace-scan");
    std::fs::write(root.join(".gitignore"), "ignored_dir/\n*.gen.rs\n")
        .unwrap_or_else(|e| panic!("write gitignore: {e}"));
    for dir in ["src", "target/debug", "node_modules/pkg", "ignored_dir"] {
        std::fs::create_dir_all(root.join(dir)).unwrap_or_else(|e| panic!("mkdir {dir}: {e}"));
    }
    std::fs::write(root.join("src/main.rs"), "fn main() { real_api(); }\n")
        .unwrap_or_else(|e| panic!("write main: {e}"));
    std::fs::write(root.join("src/api.rs"), "pub fn real_api() {}\n")
        .unwrap_or_else(|e| panic!("write api: {e}"));
    std::fs::write(root.join("target/debug/out.rs"), "pub fn real_api() {}\n")
        .unwrap_or_else(|e| panic!("write target: {e}"));
    std::fs::write(root.join("node_modules/pkg/index.rs"), "pub fn real_api() {}\n")
        .unwrap_or_else(|e| panic!("write node_modules: {e}"));
    std::fs::write(root.join("ignored_dir/skip.rs"), "pub fn real_api() {}\n")
        .unwrap_or_else(|e| panic!("write ignored_dir: {e}"));
    std::fs::write(root.join("src/stub.gen.rs"), "pub fn real_api() {}\n")
        .unwrap_or_else(|e| panic!("write gen: {e}"));
    std::fs::write(root.join("src/other.py"), "def real_api():\n    pass\n")
        .unwrap_or_else(|e| panic!("write py: {e}"));

    let main_src = "fn main() { real_api(); }\n";
    let col = main_src.find("real_api").unwrap_or(0) as u64 + 1;
    let hits = resolve_local_definitions(&root, "src/main.rs", main_src, 1, col);
    assert_eq!(hits.len(), 1, "expected only src/api.rs, got {hits:?}");
    assert_eq!(hits[0].location.path, "src/api.rs");
    assert_eq!(hits[0].location.line, 1);

    let _ = std::fs::remove_dir_all(&root);
}

/// Active LSP takes precedence over local resolution when it returns a definition target.
#[test]
fn lsp_precedence_yields_to_active_server_and_falls_back_when_empty() {
    let root = temp_workspace("lsp-precedence");
    std::fs::create_dir_all(root.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(
        root.join("src/main.rs"),
        "fn local_target() {}\nfn lsp_target() {}\nfn main() { local_target(); }\n",
    )
    .unwrap_or_else(|e| panic!("write main: {e}"));
    std::fs::write(root.join("src/remote.rs"), "pub fn lsp_target() {}\n")
        .unwrap_or_else(|e| panic!("write remote: {e}"));

    // Case 1: Active LSP returns `src/remote.rs:1` -> MUST jump there, NOT `local_target` on line 1.
    let mut state = open_state(&root, "src/main.rs");
    nav::reset_nav_order_for_test();
    let call_offset = state
        .controller
        .borrow()
        .active_document_snapshot()
        .and_then(|(s, _)| s.rfind("local_target"))
        .unwrap_or(0) as u64;
    state
        .controller
        .borrow_mut()
        .place_cursor_at_byte(call_offset, false);
    let remote_uri = path_to_file_uri(&root.join("src/remote.rs"));
    let reply = format!(
        r#"[{{"uri":"{remote_uri}","range":{{"start":{{"line":0,"character":7}},"end":{{"line":0,"character":17}}}}}}]"#
    );
    let server = attach_mock_def_server(&state, &root, reply);
    assert!(
        state.controller.borrow().lsp_supports_definition(),
        "mock server must report definitionProvider: true"
    );
    assert!(handle_go_to_definition(&mut state));
    assert!(wait_for_navigation(&mut state), "timed out waiting for LSP def; notice={:?}", state.shell.notice);
    assert!(
        state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|p| p.ends_with("src/remote.rs")),
        "active LSP must take precedence over local definition resolver"
    );
    drop(state);
    let _ = server.join();

    // Case 2: Active LSP returns `[]` -> MUST fall back immediately to AST local definition (`line 1`).
    let mut fallback_state = open_state(&root, "src/main.rs");
    nav::reset_nav_order_for_test();
    fallback_state
        .controller
        .borrow_mut()
        .place_cursor_at_byte(call_offset, false);
    let empty_server = attach_mock_def_server(&fallback_state, &root, "[]".to_owned());
    assert!(handle_go_to_definition(&mut fallback_state));
    assert!(wait_for_navigation(&mut fallback_state));
    assert_eq!(fallback_state.controller.borrow().cursor_line_1based(), 1);
    assert!(
        fallback_state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|p| p.ends_with("src/main.rs"))
    );
    drop(fallback_state);
    let _ = empty_server.join();

    let _ = std::fs::remove_dir_all(&root);
}

/// Zero-LSP `F12` and `Ctrl+Click` record nav history so `Alt+Left`/`Alt+Right` round-trip cleanly.
#[test]
fn zero_lsp_f12_and_ctrl_click_round_trip_nav_history() {
    let root = temp_workspace("nav-roundtrip");
    std::fs::create_dir_all(root.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let mut main_src = String::from("fn entry() {\n    target_fn();\n}\n");
    for idx in 4..=40 {
        main_src.push_str(&format!("// spacer {idx}\n"));
    }
    main_src.push_str("fn target_fn() {}\n");
    std::fs::write(root.join("src/main.rs"), &main_src).unwrap_or_else(|e| panic!("write: {e}"));
    std::fs::write(root.join("src/dep.rs"), "pub fn dep_fn() {}\n")
        .unwrap_or_else(|e| panic!("write dep: {e}"));

    let mut state = open_state(&root, "src/main.rs");
    nav::reset_nav_order_for_test();
    assert!(!state.controller.borrow().lsp_is_running());

    // Ctrl+Click on `target_fn()` on line 2 jumps to line 41 and returns on Alt+Left.
    let target_col = main_src
        .lines()
        .nth(1)
        .unwrap_or("")
        .find("target_fn")
        .unwrap_or(0);
    let mut ptr = PointerSelectionState::new();
    let ctrl = PointerModKeys {
        shift: false,
        ctrl: true,
        alt: false,
    };
    let _ = try_p7_primary_down(
        &mut state,
        &mut ptr,
        1000,
        Point::new(Px(40.0), Px(30.0)),
        ctrl,
        EditorPointerTarget::CodeLine {
            line_number: 2,
            byte_in_line: Some(target_col),
            rel_x_px: None,
            seg_idx: 0,
        },
    );
    assert_eq!(state.controller.borrow().cursor_line_1based(), 41);

    // Alt+Left returns straight to call site (line 2); Alt+Right returns to line 41.
    assert!(nav::navigate_unified_history(&mut state, false));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 2);
    assert!(nav::navigate_unified_history(&mut state, true));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 41);

    // Unresolved identifier reports subtle notice without polluting navigation history.
    let missing_offset = main_src.find("spacer").unwrap_or(0) as u64;
    state
        .controller
        .borrow_mut()
        .place_cursor_at_byte(missing_offset, false);
    state.shell.notice = None;
    let back_before = state.shell.w6.tabs_ui.nav_history.back_len();
    assert!(handle_go_to_definition(&mut state));
    assert_eq!(
        state.shell.notice.as_deref(),
        Some(crate::workbench_app::i18n::tr("dialog-lsp-no-definition").as_str())
    );
    assert_eq!(
        state.shell.w6.tabs_ui.nav_history.back_len(),
        back_before
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// Multi-hop `A -> B -> C` local jumps use a single nav stack with no stale bounce-back on `Alt+Left`.
#[test]
fn multi_hop_local_goto_def_back_forward_has_no_duplicate_stack_entries() {
    let root = temp_workspace("multi-hop-nav");
    std::fs::create_dir_all(root.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let mut main_src = String::from("fn entry() {\n    mid_fn();\n}\n");
    for idx in 4..=40 {
        main_src.push_str(&format!("// spacer {idx}\n"));
    }
    main_src.push_str("fn mid_fn() {\n    leaf_fn();\n}\n");
    for idx in 44..=80 {
        main_src.push_str(&format!("// tail {idx}\n"));
    }
    main_src.push_str("fn leaf_fn() {}\n");
    std::fs::write(root.join("src/main.rs"), &main_src).unwrap_or_else(|e| panic!("write: {e}"));

    let mut state = open_state(&root, "src/main.rs");
    nav::reset_nav_order_for_test();
    assert!(!state.controller.borrow().lsp_is_running());

    // Hop 1: A (line 2: `mid_fn()`) -> B (line 41: `fn mid_fn()`).
    let mid_call_off = main_src.find("mid_fn()").unwrap_or(0) as u64;
    state
        .controller
        .borrow_mut()
        .place_cursor_at_byte(mid_call_off, false);
    assert!(handle_go_to_definition(&mut state));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 41);

    // Hop 2: B (line 42: `leaf_fn()`) -> C (line 81: `fn leaf_fn()`).
    let leaf_call_off = main_src.find("leaf_fn()").unwrap_or(0) as u64;
    state
        .controller
        .borrow_mut()
        .place_cursor_at_byte(leaf_call_off, false);
    assert!(handle_go_to_definition(&mut state));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 81);

    // Single-stack invariant: tabs_ui.nav_history stayed empty; lsp_bridge holds exactly 2 entries.
    assert_eq!(state.shell.w6.tabs_ui.nav_history.back_len(), 0);
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 2);

    // Alt+Left #1 -> B (line 42), Alt+Left #2 -> A (line 2), Alt+Left #3 stays at A (no bounce to B!).
    assert!(nav::navigate_unified_history(&mut state, false));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 42);
    assert!(nav::navigate_unified_history(&mut state, false));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 2);
    state.shell.notice = None;
    assert!(!nav::navigate_unified_history(&mut state, false));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 2);
    assert_eq!(
        state.shell.notice.as_deref(),
        Some(crate::workbench_app::i18n::tr("editor-nav-history-oldest").as_str())
    );

    // Alt+Right #1 -> B (line 42), Alt+Right #2 -> C (line 81), Alt+Right #3 stays at C.
    assert!(nav::navigate_unified_history(&mut state, true));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 42);
    assert!(nav::navigate_unified_history(&mut state, true));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 81);
    state.shell.notice = None;
    assert!(!nav::navigate_unified_history(&mut state, true));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 81);
    assert_eq!(
        state.shell.notice.as_deref(),
        Some(crate::workbench_app::i18n::tr("editor-nav-history-newest").as_str())
    );

    let _ = std::fs::remove_dir_all(&root);
}
