// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 16 regression tests for `Alt+F7` Find References, `Shift+F6` cross-file Rename modal
//! input/routing/apply, `-32801 content modified` retry, and EN/ZH edit pluralization.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::i18n::{ArgValue, EvalContext, LocaleId, format_message, load_embedded_locale};
use kode_lsp::{
    CancellationToken, ChannelPeer, ChannelTransport, JsonRpcMessage, JsonRpcRequest, LspTransport,
    NavLocation, RpcId, path_to_canonical_uri,
};
use kpui::platform::PlatformEvent;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, Px, ReduceError, ScopeId, SemanticRole, Size,
    SlotWriter, Tx, ValueState, WindowId,
};

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::diff_lsp_events::async_navigation::handle_wake;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::lsp::real_ops::PendingRenamePlan;
use crate::workbench_app::lsp::real_ops::async_navigation::retry_on_content_modified;
use crate::workbench_app::messages::git_log_lsp::{W9Msg, dispatch_w9_action};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::RegionScopes;
use crate::workbench_app::{ViewportShare, WorkbenchApp};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);
const WAIT: Duration = Duration::from_secs(3);

fn temp_crate(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "kode-w16-lsp-{tag}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"w16_ref\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap_or_else(|e| panic!("write Cargo.toml: {e}"));
    std::fs::write(
        src.join("lib.rs"),
        "/// Adds two ints.\npub fn compute_value(a: i32, b: i32) -> i32 {\n    (a + b) * 2\n}\n",
    )
    .unwrap_or_else(|e| panic!("write lib.rs: {e}"));
    std::fs::write(
        src.join("main.rs"),
        "use w16_ref::compute_value;\n\nfn main() {\n    let ans = compute_value(2, 3);\n    println!(\"{ans}\");\n}\n",
    )
    .unwrap_or_else(|e| panic!("write main.rs: {e}"));
    let root = std::fs::canonicalize(&dir).unwrap_or(dir);
    (root.clone(), root.join("src/lib.rs"), root.join("src/main.rs"))
}

fn expect_request(peer: &ChannelPeer, method: &str) -> JsonRpcRequest {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let msg = peer
            .receive(WAIT)
            .unwrap_or_else(|e| panic!("receive: {e:?}"))
            .unwrap_or_else(|| panic!("mock lsp receive timed out"));
        match msg {
            JsonRpcMessage::Request(req) if req.method == method => return req,
            JsonRpcMessage::Request(req)
                if matches!(
                    req.method.as_str(),
                    "textDocument/inlayHint" | "textDocument/documentSymbol"
                ) =>
            {
                reply_result(peer, &req, "null");
            }
            JsonRpcMessage::Notification(_) => continue,
            other => panic!("expected request {method}, got {other:?}"),
        }
    }
    panic!("timed out waiting for request {method}");
}

fn has_new_name(req: &JsonRpcRequest, expected: &str) -> bool {
    let pair = format!("\"newName\":\"{expected}\"");
    req.params
        .as_ref()
        .is_some_and(|params| params.to_string().contains(&pair))
}

fn reply_result(peer: &ChannelPeer, req: &JsonRpcRequest, result_json: &str) {
    let RpcId::Number(id) = req.id else {
        panic!("expected numeric rpc id");
    };
    let body = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result_json}}}");
    peer.send_raw_body(body.into_bytes())
        .unwrap_or_else(|e| panic!("reply_result: {e:?}"));
}

fn reply_error(peer: &ChannelPeer, req: &JsonRpcRequest, code: i64, message: &str) {
    let RpcId::Number(id) = req.id else {
        panic!("expected numeric rpc id");
    };
    let body = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{code},\"message\":\"{message}\"}}}}"
    );
    peer.send_raw_body(body.into_bytes())
        .unwrap_or_else(|e| panic!("reply_error: {e:?}"));
}

fn rename_edit_json(lib_uri: &str, main_uri: &str, new_name: &str) -> String {
    format!(
        "{{\"documentChanges\":[\
            {{\"textDocument\":{{\"uri\":\"{lib_uri}\",\"version\":null}},\"edits\":[{{\"range\":{{\"start\":{{\"line\":1,\"character\":7}},\"end\":{{\"line\":1,\"character\":20}}}},\"newText\":\"{new_name}\"}}]}},\
            {{\"textDocument\":{{\"uri\":\"{main_uri}\",\"version\":1}},\"edits\":[\
                {{\"range\":{{\"start\":{{\"line\":0,\"character\":13}},\"end\":{{\"line\":0,\"character\":26}}}},\"newText\":\"{new_name}\"}},\
                {{\"range\":{{\"start\":{{\"line\":3,\"character\":14}},\"end\":{{\"line\":3,\"character\":27}}}},\"newText\":\"{new_name}\"}}\
            ]}}\
        ]}}"
    )
}

fn start_mock_lsp(
    controller: &Rc<RefCell<KodeWorkbench>>,
    root: &Path,
    done: Arc<AtomicBool>,
    after_init: impl FnOnce(&ChannelPeer) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    let (transport, peer) = ChannelTransport::pair();
    let root_uri = path_to_canonical_uri(root);
    let dyn_transport: Arc<dyn LspTransport> = Arc::new(transport);
    let server = std::thread::Builder::new()
        .name("kode-mock-lsp".to_owned())
        .spawn(move || {
            let init_req = expect_request(&peer, "initialize");
            peer.respond_initialize_utf16(init_req.id)
                .unwrap_or_else(|e| panic!("init reply: {e:?}"));
            after_init(&peer);
            while !done.load(Ordering::Relaxed) {
                if let Ok(Some(JsonRpcMessage::Request(req))) =
                    peer.receive(Duration::from_millis(25))
                {
                    reply_result(&peer, &req, "null");
                    if req.method == "shutdown" {
                        break;
                    }
                }
            }
        })
        .unwrap_or_else(|e| panic!("spawn mock lsp: {e}"));
    controller
        .borrow_mut()
        .attach_mock_lsp_for_test("mock-ra", dyn_transport, Some(&root_uri))
        .unwrap_or_else(|e| panic!("attach: {e}"));
    server
}

fn key_ev(vk: u32, pressed: bool, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed,
        modifiers,
    }
}

fn text_ev(text: &str) -> PlatformEvent {
    PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: text.to_owned(),
        from_ime: false,
    }
}

fn wait_wake_until(state: &mut WorkbenchState, pred: impl Fn(&WorkbenchState) -> bool) {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let _ = handle_wake(state);
        if pred(state) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "wake timeout; notice={:?} peek={} rename={}",
        state.shell.notice,
        state.lsp_bridge.peek().open,
        state.lsp_bridge.rename_preview().open
    );
}

fn build_state(root: &Path) -> WorkbenchState {
    let mut controller = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("controller: {e}"));
    controller
        .open_file_at("src/main.rs", 4, 22)
        .unwrap_or_else(|e| panic!("open main.rs: {e}"));
    WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID)
}

#[test]
fn alt_f7_find_references_opens_multifile_picker_and_jumps_to_lib_rs() {
    let (root, lib_rs, main_rs) = temp_crate("refs");
    let mut state = build_state(&root);
    let (lib_uri, main_uri) = (path_to_canonical_uri(&lib_rs), path_to_canonical_uri(&main_rs));
    let done = Arc::new(AtomicBool::new(false));
    let server = start_mock_lsp(&state.controller, &root, Arc::clone(&done), move |peer| {
        let req = expect_request(peer, "textDocument/references");
        let refs_json = format!(
            "[{{\"uri\":\"{lib_uri}\",\"range\":{{\"start\":{{\"line\":1,\"character\":7}},\"end\":{{\"line\":1,\"character\":20}}}}}},\
              {{\"uri\":\"{main_uri}\",\"range\":{{\"start\":{{\"line\":0,\"character\":13}},\"end\":{{\"line\":0,\"character\":26}}}}}},\
              {{\"uri\":\"{main_uri}\",\"range\":{{\"start\":{{\"line\":3,\"character\":14}},\"end\":{{\"line\":3,\"character\":27}}}}}}]"
        );
        reply_result(peer, &req, &refs_json);
    });

    let _ = handle_platform_event(&mut state, &key_ev(0x12, true, 0));
    assert!(handle_platform_event(&mut state, &key_ev(0x76, true, 0)));
    let _ = handle_platform_event(&mut state, &key_ev(0x76, false, 0));
    let _ = handle_platform_event(&mut state, &key_ev(0x12, false, 0));
    wait_wake_until(&mut state, |st| st.lsp_bridge.peek().open);

    assert!(!state.lsp_bridge.navigation_stream_active());
    let locs = state.lsp_bridge.peek().locations.clone();
    assert_eq!(locs.len(), 3);
    let lib_idx = locs
        .iter()
        .position(|l| l.path.ends_with("src/lib.rs") && l.line == 2)
        .unwrap_or_else(|| panic!("missing lib.rs:2 hit in {locs:?}"));
    assert!(locs.iter().any(|l| l.path.ends_with("src/main.rs") && l.line == 4));

    dispatch_w9_action(&mut state, W9Msg::LspJumpPeek(lib_idx))
        .unwrap_or_else(|e| panic!("jump peek: {e}"));
    let (active_path, active_line, _) = state
        .controller
        .borrow()
        .active_nav_location()
        .unwrap_or_else(|| panic!("missing active location"));
    assert!(active_path.ends_with("src/lib.rs"), "got {active_path}");
    assert_eq!(active_line, 2);

    done.store(true, Ordering::Relaxed);
    server.join().unwrap_or_else(|_| panic!("refs server panicked"));
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

fn exercise_rename_modal_editing(state: &mut WorkbenchState) {
    assert_eq!(state.lsp_bridge.rename_preview().new_name, "compute_value");
    assert!(state.lsp_bridge.rename_preview().select_all);
    let sig_before = state.lsp_bridge.overlay_impact_hash();
    assert!(handle_platform_event(state, &text_ev("calc_value")));
    assert_eq!(state.lsp_bridge.rename_preview().new_name, "calc_value");
    assert!(!state.lsp_bridge.rename_preview().select_all);
    assert_ne!(state.lsp_bridge.overlay_impact_hash(), sig_before);
    assert!(handle_platform_event(state, &key_ev(0x24, true, 0)));
    assert!(handle_platform_event(state, &key_ev(0x2E, true, 0)));
    assert_eq!(state.lsp_bridge.rename_preview().new_name, "alc_value");
    assert!(handle_platform_event(state, &key_ev(0x23, true, 0)));
    assert!(handle_platform_event(state, &key_ev(0x08, true, 0)));
    assert_eq!(state.lsp_bridge.rename_preview().new_name, "alc_valu");
    assert!(handle_platform_event(state, &key_ev(0x41, true, 2)));
    assert!(state.lsp_bridge.rename_preview().select_all);
    assert!(handle_platform_event(state, &text_ev("calc_value")));
    assert_eq!(state.lsp_bridge.rename_preview().new_name, "calc_value");
}

#[test]
fn shift_f6_rename_prefills_selected_symbol_edits_both_files_and_retries_content_modified() {
    let (root, lib_rs, main_rs) = temp_crate("rename");
    let mut state = build_state(&root);
    let (lib_uri, main_uri) = (path_to_canonical_uri(&lib_rs), path_to_canonical_uri(&main_rs));
    let done = Arc::new(AtomicBool::new(false));
    let server = start_mock_lsp(&state.controller, &root, Arc::clone(&done), move |peer| {
        let preview_req = expect_request(peer, "textDocument/rename");
        assert!(has_new_name(&preview_req, "compute_value_renamed"));
        reply_result(peer, &preview_req, &rename_edit_json(&lib_uri, &main_uri, "compute_value_renamed"));

        let apply_1 = expect_request(peer, "textDocument/rename");
        assert!(has_new_name(&apply_1, "calc_value"));
        reply_error(peer, &apply_1, -32801, "content modified");

        let apply_2 = expect_request(peer, "textDocument/rename");
        assert!(has_new_name(&apply_2, "calc_value"));
        reply_result(peer, &apply_2, &rename_edit_json(&lib_uri, &main_uri, "calc_value"));
    });

    let _ = handle_platform_event(&mut state, &key_ev(0x10, true, 0));
    assert!(handle_platform_event(&mut state, &key_ev(0x75, true, 0)));
    let _ = handle_platform_event(&mut state, &key_ev(0x75, false, 0));
    let _ = handle_platform_event(&mut state, &key_ev(0x10, false, 0));
    wait_wake_until(&mut state, |st| st.lsp_bridge.rename_preview().open);
    exercise_rename_modal_editing(&mut state);

    state.lsp_bridge.clear_pointer_hover_keep_navigation();
    assert!(handle_platform_event(&mut state, &key_ev(0x0D, true, 0)));
    wait_wake_until(&mut state, |st| {
        st.shell.notice.as_deref().is_some_and(|n| n.contains("2 files"))
    });
    done.store(true, Ordering::Relaxed);
    server.join().unwrap_or_else(|_| panic!("rename server panicked"));

    let main_mem = state.controller.borrow().active_document_snapshot().unwrap_or_else(|| panic!("main")).0;
    assert!(main_mem.contains("use w16_ref::calc_value;") && main_mem.contains("let ans = calc_value(2, 3);"));
    assert!(!main_mem.contains("compute_value"));
    let lib_disk = std::fs::read_to_string(&lib_rs).unwrap_or_else(|e| panic!("read lib: {e}"));
    assert!(lib_disk.contains("pub fn calc_value(a: i32, b: i32)") && !lib_disk.contains("compute_value"));
    assert_eq!(state.shell.notice.as_deref(), Some("Applied rename across 2 files"));

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

struct SeededLspOverlaysApp {
    inner: WorkbenchApp,
    seed: fn(&mut WorkbenchState),
}

impl Application for SeededLspOverlaysApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = self.inner.initial_state();
        (self.seed)(&mut state.0);
        state
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.inner.register(setup)
    }

    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) {
        self.inner.emit(state, routes, scope, writer);
    }

    fn reducer() -> fn(&mut Self::State, Self::Message, &mut Tx) -> Result<(), ReduceError> {
        WorkbenchApp::reducer()
    }
}

fn seed_peek_and_rename(state: &mut WorkbenchState) {
    state.lsp_bridge.open_peek(
        "References".to_owned(),
        vec![NavLocation::new("src/lib.rs", 2, 8), NavLocation::new("src/main.rs", 4, 15)],
    );
    state.lsp_bridge.open_rename_preview_for_edit(
        "compute_value".to_owned(),
        "compute_value_renamed".to_owned(),
        PendingRenamePlan::default(),
    );
    let rp = state.lsp_bridge.rename_preview_mut();
    rp.open = true;
    rp.files.push(("src/lib.rs".to_owned(), 1));
    rp.files.push(("src/main.rs".to_owned(), 2));
}

#[test]
fn peek_list_items_and_rename_textbox_expose_a11y_semantics() {
    let scopes_cell = Rc::new(Cell::new(None));
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(env!("CARGO_MANIFEST_DIR")).unwrap_or_else(|e| panic!("{e}")),
    ));
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(13.0);
    let app = SeededLspOverlaysApp {
        inner: WorkbenchApp::new(controller, &settings)
            .with_host_context(viewport, ViewportShare::new(Cell::new(viewport)), WindowId::INVALID)
            .with_regions(Rc::clone(&scopes_cell), Arc::default()),
        seed: seed_peek_and_rename,
    };
    let mut runtime = AppRuntime::new(app, HeadlessHost::new(viewport)).unwrap_or_else(|e| panic!("{e:?}"));
    let mut next = || runtime.create_scope().unwrap_or_else(|e| panic!("{e:?}"));
    let scopes = RegionScopes {
        root: next(), topbar: next(), left: next(), editor: next(),
        bottom: next(), right: next(), status: next(), overlay: next(),
    };
    let overlay = scopes.overlay;
    scopes_cell.set(Some(scopes));
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e:?}"));
    let kernel = runtime.kernel();
    let count = kernel.committed_scope_slots(overlay).map_or(0, |s| s.len() as u32);
    let (mut saw_lib, mut saw_main, mut saw_box) = (false, false, false);
    for idx in 0..count {
        if let Some((role, name, value, _)) = kernel.committed_a11y_meta(overlay, idx) {
            saw_lib |= role == SemanticRole::ListItem && name.contains("lib.rs:2");
            saw_main |= role == SemanticRole::ListItem && name.contains("main.rs:4");
            saw_box |= role == SemanticRole::TextBox && name == "Rename symbol" && value == Some("compute_value");
        }
    }
    assert!(saw_lib && saw_main && saw_box, "lib={saw_lib} main={saw_main} box={saw_box}");
}

#[test]
fn rename_pluralization_en_and_zh_and_cancel_stops_retry() {
    let en = load_embedded_locale(LocaleId::EnUs).unwrap_or_else(|e| panic!("en ftl: {e:?}"));
    let zh = load_embedded_locale(LocaleId::ZhCn).unwrap_or_else(|e| panic!("zh ftl: {e:?}"));
    let fmt = |locale, primary, key, args| {
        format_message(&EvalContext { locale, args, platform: "windows", primary, fallback: &en, debug_missing: true }, key)
    };
    assert_eq!(fmt(LocaleId::EnUs, &en, "editor-lsp-rename-file-edits", &[("path", ArgValue::Str("src/lib.rs")), ("edits", ArgValue::Int(1))]), "src/lib.rs (1 edit)");
    assert_eq!(fmt(LocaleId::EnUs, &en, "editor-lsp-rename-file-edits", &[("path", ArgValue::Str("src/main.rs")), ("edits", ArgValue::Int(2))]), "src/main.rs (2 edits)");
    assert_eq!(fmt(LocaleId::ZhCn, &zh, "editor-lsp-rename-file-edits", &[("path", ArgValue::Str("src/lib.rs")), ("edits", ArgValue::Int(1))]), "src/lib.rs（1 处修改）");
    assert_eq!(fmt(LocaleId::EnUs, &en, "dialog-lsp-rename-applied", &[("count", ArgValue::Int(1))]), "Applied rename in 1 file");
    assert_eq!(fmt(LocaleId::EnUs, &en, "dialog-lsp-rename-applied", &[("count", ArgValue::Int(2))]), "Applied rename across 2 files");

    let cancel = CancellationToken::default();
    cancel.cancel();
    let mut attempts = 0_usize;
    let res = retry_on_content_modified(&cancel, || {
        attempts += 1;
        Err::<(), _>(kode_lsp::LspError::ServerResponse { code: -32801, message: "content modified".to_owned(), data: None })
    });
    assert_eq!(attempts, 1);
    assert!(matches!(res, Err(kode_lsp::LspError::Cancelled)));
}
