// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end integration tests for gutter right-click menu, blame column emission,
//! hover tooltips, click-to-reveal in Git Log, Escape dismissal, and zero closed overhead.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{HeadlessHost, Point, Px, SemanticRole, Size, WindowId};

use super::*;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::overlays::gutter_menu::{
    GutterMenuAction, is_gutter_menu_open, try_reduce_gutter_menu_op,
};
use crate::workbench_app::input::editor::EditorPointerTarget;
use crate::workbench_app::input::handle_editor_secondary_target;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PanelId;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_git_repo(name: &str, body: &str) -> (PathBuf, String, WorkbenchState) {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("kode-w38-blame-{name}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let git = |args: &[&str]| -> String {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "alice@example.com"]);
    git(&["config", "user.name", "Alice Dev"]);
    fs::write(root.join("lib.rs"), body).unwrap_or_else(|e| panic!("write: {e}"));
    git(&["add", "lib.rs"]);
    git(&["commit", "--quiet", "-m", "feat: blame fixture"]);
    let oid = git(&["rev-parse", "HEAD"]);
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("lib.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;
    (root, oid, state)
}

#[test]
fn gutter_right_click_opens_menu_and_escape_unwinds_cleanly() {
    let (root, _oid, mut state) = temp_git_repo("rclick", "fn a() {}\nfn b() {}\n");
    let pos = Point::new(Px(64.0), Px(120.0));
    assert!(handle_editor_secondary_target(
        &mut state,
        EditorPointerTarget::Gutter { line_number: 2 },
        pos,
    ));
    assert!(is_gutter_menu_open(&state));
    assert!(state.shell.w6.editor_context_menu.is_none());
    let snap = state.shell.w6.git_gutter_sync.gutter_menu();
    assert_eq!(snap.as_ref().map(|m| m.line_number), Some(2));
    assert_eq!(snap.as_ref().map(|m| m.anchor_pos), Some((64.0, 120.0)));

    // Escape closes the gutter menu as a single overlay layer.
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x1B,
            pressed: true,
            modifiers: 0,
        },
    ));
    assert!(!is_gutter_menu_open(&state));

    // Secondary-clicking code text opens the regular editor menu and closes any gutter menu.
    assert!(handle_editor_secondary_target(
        &mut state,
        EditorPointerTarget::Gutter { line_number: 1 },
        pos,
    ));
    assert!(handle_editor_secondary_target(
        &mut state,
        EditorPointerTarget::CodeLine {
            line_number: 1,
            byte_in_line: Some(0),
            rel_x_px: None,
            seg_idx: 0,
        },
        Point::new(Px(220.0), Px(120.0)),
    ));
    assert!(!is_gutter_menu_open(&state));
    assert!(state.shell.w6.editor_context_menu.is_some());

    drop(state);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gutter_menu_actions_annotate_copy_toggle_and_reveal_commit_in_git_log() {
    let (root, oid, mut state) = temp_git_repo("actions", "fn first() {}\nfn second() {}\n");
    let porcelain = format!(
        "{oid} 1 1 2\nauthor Alice Dev\nauthor-time 1798588800\nsummary feat: blame fixture\nfilename lib.rs\n\tfn first() {{}}\n{oid} 2 2\n\tfn second() {{}}\n"
    );
    let lines: Vec<(u64, BlameLineInfo, i64)> = kode_git::parse_blame_porcelain(&porcelain)
        .into_iter()
        .enumerate()
        .map(|(i, info)| ((i + 1) as u64, info, 1_798_588_800))
        .collect();
    let rev = state.controller.borrow().active_tab().map_or(0, |t| t.buffer().revision().raw());
    state.shell.w6.git_gutter_sync.blame_store_for_test("lib.rs", rev, lines);

    // Closed gutter -> Annotate with Git Blame enables blame from cache.
    assert!(handle_editor_secondary_target(
        &mut state,
        EditorPointerTarget::Gutter { line_number: 1 },
        Point::new(Px(40.0), Px(96.0)),
    ));
    assert!(try_reduce_gutter_menu_op(&mut state, GutterMenuAction::AnnotateWithBlame.raw()));
    assert!(state.shell.w6.blame_visible);
    assert_eq!(state.shell.w6.blame_lines.len(), 2);

    // Open gutter -> Copy Commit Hash writes full OID to clipboard.
    assert!(handle_editor_secondary_target(
        &mut state,
        EditorPointerTarget::Gutter { line_number: 2 },
        Point::new(Px(40.0), Px(118.0)),
    ));
    assert_eq!(
        state.shell.w6.git_gutter_sync.gutter_menu().and_then(|m| m.commit_oid),
        Some(oid.clone())
    );
    assert!(try_reduce_gutter_menu_op(&mut state, GutterMenuAction::CopyCommitHash.raw()));
    assert!(state.pending_commands.iter().any(|cmd| matches!(
        cmd,
        PlatformCommand::SetClipboardText { text } if text == &oid
    )));

    // Copy Line Reference writes `<rel>:<line>`.
    assert!(handle_editor_secondary_target(
        &mut state,
        EditorPointerTarget::Gutter { line_number: 2 },
        Point::new(Px(40.0), Px(118.0)),
    ));
    assert!(try_reduce_gutter_menu_op(&mut state, GutterMenuAction::CopyLineReference.raw()));
    assert!(state.pending_commands.iter().any(|cmd| matches!(
        cmd,
        PlatformCommand::SetClipboardText { text } if text == "lib.rs:2"
    )));

    // Clicking a blame row reveals that commit in Git Log (selected directly or filtered by OID).
    assert!(try_reduce_gutter_menu_op(&mut state, BLAME_REVEAL_LINE_BASE + 2));
    assert!(state.shell.bottom.open);
    assert_eq!(state.shell.bottom.active, PanelId::Git);
    let revealed = state.controller.borrow().git_log().selected_handle_for_ui().is_some()
        || state.controller.borrow().git_log().active_filter().query == oid[..7];
    assert!(revealed, "expected commit {} selected or filtered in Git Log", &oid[..7]);
    assert_eq!(state.shell.w6.git_log_query, &oid[..7]);

    // Toggle line numbers flips cleanly.
    let initial_ln = state.shell.settings.line_numbers;
    assert!(try_reduce_gutter_menu_op(&mut state, GutterMenuAction::ToggleLineNumbers.raw()));
    assert_eq!(state.shell.settings.line_numbers, !initial_ln);

    // Close Annotations clears immediately.
    assert!(try_reduce_gutter_menu_op(&mut state, GutterMenuAction::CloseAnnotations.raw()));
    assert!(!state.shell.w6.blame_visible);
    assert!(state.shell.w6.blame_lines.is_empty());

    drop(state);
    let _ = fs::remove_dir_all(&root);
}

fn init_emit_fixture(name: &str, file: &str, body: &str) -> (PathBuf, String) {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("kode-w38-{name}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let git = |args: &[&str]| -> String {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "alice@example.com"]);
    git(&["config", "user.name", "Alice Dev"]);
    fs::write(root.join(file), body).unwrap_or_else(|e| panic!("write: {e}"));
    git(&["add", file]);
    git(&["commit", "--quiet", "-m", "feat: emit"]);
    let oid = git(&["rev-parse", "HEAD"]);
    (root, oid)
}

#[test]
fn blame_gutter_emits_only_when_open_and_has_zero_overhead_when_closed() {
    let (root, oid) = init_emit_fixture("emit", "main.rs", "fn alpha() {}\nfn beta() {}\n");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("main.rs");
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("open: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("frame closed: {e}"));
    let closed_buttons = editor_button_labels(&session);
    assert!(
        !closed_buttons.iter().any(|l| l.starts_with("Blame ")),
        "closed annotations must emit zero blame cells: {closed_buttons:?}"
    );

    // Populate blame cache and turn annotations ON through the real gutter menu route.
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let porcelain = format!(
            "{oid} 1 1 2\nauthor Alice Dev\nauthor-time 1798588800\nsummary feat: emit\nfilename main.rs\n\tfn alpha() {{}}\n{oid} 2 2\n\tfn beta() {{}}\n"
        );
        let lines: Vec<(u64, BlameLineInfo, i64)> = kode_git::parse_blame_porcelain(&porcelain)
            .into_iter()
            .enumerate()
            .map(|(i, info)| ((i + 1) as u64, info, 1_798_588_800))
            .collect();
        let rev = st.0.controller.borrow().active_tab().map_or(0, |t| t.buffer().revision().raw());
        st.0.shell.w6.git_gutter_sync.blame_store_for_test("main.rs", rev, lines);
    }
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::W10(
            crate::workbench_app::messages::chrome_layout::W10Msg::GutterPopupOp(
                GutterMenuAction::AnnotateWithBlame.raw(),
            ),
        ))
        .unwrap_or_else(|e| panic!("annotate dispatch: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("frame open: {e}"));
    let open_buttons = editor_button_labels(&session);
    assert!(
        open_buttons.iter().any(|l| l.starts_with(&format!("Blame {}", &oid[..7]))),
        "open annotations must emit clickable blame cells: {open_buttons:?}"
    );

    // Closing removes all blame cells immediately.
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::W10(
            crate::workbench_app::messages::chrome_layout::W10Msg::GutterPopupOp(
                GutterMenuAction::CloseAnnotations.raw(),
            ),
        ))
        .unwrap_or_else(|e| panic!("close dispatch: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("frame closed again: {e}"));
    let after_buttons = editor_button_labels(&session);
    assert!(!after_buttons.iter().any(|l| l.starts_with("Blame ")));

    drop(session);
    let _ = fs::remove_dir_all(&root);
}

fn editor_button_labels(session: &crate::fixture::WorkbenchSession<HeadlessHost>) -> Vec<String> {
    let kernel = session.runtime.kernel();
    let Some(slots) = kernel.committed_scope_slots(session.scopes.editor) else {
        return Vec::new();
    };
    slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| {
            let (role, name) = kernel.committed_a11y(session.scopes.editor, idx as u32)?;
            (role == SemanticRole::Button).then_some(name.to_owned())
        })
        .collect()
}

#[derive(Debug, Default)]
struct LiveGutterState {
    step: u8,
    pending_click: Option<Point<Px>>,
    gutter_rclick_invalidated_overlay: bool,
    fold_rclick_opened_gutter_menu: bool,
    blame_wake_invalidated_editor: bool,
    blame_cell_width: f32,
    saw_annotate_item: bool,
    saw_close_item: bool,
    blame_labels_seen: Vec<String>,
    polls: u32,
    primary_click_hit_kept: bool,
}

struct LiveGutterApp {
    inner: crate::workbench_app::WorkbenchApp,
    probe: Rc<RefCell<LiveGutterState>>,
}

impl kpui::prelude::Application for LiveGutterApp {
    type State = kpui::prelude::ValueState<WorkbenchState>;
    type Message = crate::workbench_app::messages::WorkbenchMsg;
    type Routes = crate::workbench_app::messages::WorkbenchRoutes;
    fn initial_state(&self) -> Self::State { self.inner.initial_state() }
    fn register(&mut self, setup: &mut kpui::prelude::AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> { self.inner.register(setup) }
    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: kpui::types::ScopeId, writer: &mut SlotWriter) { self.inner.emit(state, routes, scope, writer); }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> { crate::workbench_app::WorkbenchApp::reducer() }
    fn on_platform_event_with_ctx(
        &mut self, state: &mut Self::State, event: &PlatformEvent, ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        use kpui::platform::PointerButton;
        use kpui::prelude::LocalNodeKey;
        use crate::workbench_app::emit::overlays::gutter_menu::GUTTER_MENU_CARD_KEY;
        use crate::workbench_app::regions::{REGION_EDITOR, REGION_OVERLAY};
        if matches!(event, PlatformEvent::IdleTimeout) {
            let step = self.probe.borrow().step;
            let surface_key = LocalNodeKey::semantic(NodeKey::from_str("kode/editor/surface"));
            let row1 = kode_editor::visual_row_node_key(NodeKey::from_str("kode/editor/surface").child(10), 1, 0);
            let rdown = |position| PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Secondary, pressed: true, position };
            match step {
                0 => {
                    let s = ctx.node_bounds(surface_key).unwrap_or_else(|| panic!("surface bounds"));
                    let r = ctx.node_bounds(LocalNodeKey::semantic(row1)).unwrap_or_else(|| panic!("row1 bounds"));
                    let pos = Point::new(Px(s.origin.x.0 + 18.0), Px(r.origin.y.0 + r.size.height.0 * 0.5));
                    let inv = self.inner.on_platform_event_with_ctx(state, &rdown(pos), ctx);
                    let mut p = self.probe.borrow_mut();
                    p.gutter_rclick_invalidated_overlay = inv.work_for(REGION_OVERLAY).is_some();
                    p.step = 1;
                    return inv;
                }
                1 => {
                    let fold = ctx.node_bounds(LocalNodeKey::semantic(row1.child(8))).unwrap_or_else(|| panic!("fold bounds"));
                    let fold_pt = Point::new(Px(fold.origin.x.0 + fold.size.width.0 * 0.5), Px(fold.origin.y.0 + fold.size.height.0 * 0.5));
                    let inv = self.inner.on_platform_event_with_ctx(state, &rdown(fold_pt), ctx);
                    let mut p = self.probe.borrow_mut();
                    p.fold_rclick_opened_gutter_menu = state.0.shell.w6.git_gutter_sync.gutter_menu().is_some()
                        && state.0.shell.w6.editor_context_menu.is_none();
                    p.step = 2;
                    return inv;
                }
                2 | 5 => {
                    let item = ctx.node_bounds(LocalNodeKey::semantic(GUTTER_MENU_CARD_KEY.child(10))).unwrap_or_else(|| panic!("menu item bounds"));
                    let pt = Point::new(Px(item.origin.x.0 + item.size.width.0 * 0.5), Px(item.origin.y.0 + item.size.height.0 * 0.5));
                    let mut p = self.probe.borrow_mut();
                    if step == 2 { p.saw_annotate_item = true; } else { p.saw_close_item = true; }
                    p.pending_click = Some(pt);
                    p.step = step + 1;
                    return kpui::Invalidation::none();
                }
                4 => {
                    let cell = ctx.node_bounds(LocalNodeKey::semantic(row1.child(BLAME_CELL_CHILD_INDEX))).unwrap_or_else(|| panic!("blame cell bounds"));
                    let pt = Point::new(Px(cell.origin.x.0 + cell.size.width.0 * 0.5), Px(cell.origin.y.0 + cell.size.height.0 * 0.5));
                    let inv = self.inner.on_platform_event_with_ctx(state, &rdown(pt), ctx);
                    let mut p = self.probe.borrow_mut();
                    p.blame_cell_width = cell.size.width.0;
                    p.blame_labels_seen = state.0.shell.w6.blame_lines.iter().map(|(_, i, _)| format_blame_gutter_label(i, false)).collect();
                    p.step = 5;
                    return inv;
                }
                _ => return kpui::Invalidation::none(),
            }
        }
        if matches!(event, PlatformEvent::PointerButton { button: PointerButton::Primary, .. }) && self.probe.borrow().step == 3 {
            let inv = self.inner.on_platform_event_with_ctx(state, event, ctx);
            if matches!(event, PlatformEvent::PointerButton { pressed: true, .. }) {
                self.probe.borrow_mut().primary_click_hit_kept = state.0.shell.w6.git_gutter_sync.gutter_menu().is_some();
            }
            return inv;
        }
        let had_blame = !state.0.shell.w6.blame_lines.is_empty();
        let inv = self.inner.on_platform_event_with_ctx(state, event, ctx);
        if matches!(event, PlatformEvent::WakeRequested) {
            let mut p = self.probe.borrow_mut();
            if p.step == 3 && !had_blame && !state.0.shell.w6.blame_lines.is_empty() {
                p.blame_wake_invalidated_editor = inv.work_for(REGION_EDITOR).is_some();
                p.step = 4;
            }
        }
        inv
    }
}

#[derive(Debug)]
struct LiveGutterHost {
    probe: Rc<RefCell<LiveGutterState>>,
    click_phase: u8,
}

impl kpui::host::RuntimeHost for LiveGutterHost {
    fn window_id(&self) -> Option<WindowId> { Some(WindowId::INVALID) }
    fn viewport(&self) -> Size<Px> { Size::new(Px(1280.0), Px(820.0)) }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor { kpui::prelude::ScaleFactor::STANDARD_1X }
    fn present(&mut self, _plan: &kpui::prelude::FramePlan) -> Result<(), kpui::host::HostError> { Ok(()) }
    fn capabilities(&self) -> kpui::prelude::HostCapabilities {
        kpui::prelude::HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, kpui::host::HostError> {
        let (step, pending) = { let p = self.probe.borrow(); (p.step, p.pending_click) };
        if let Some(pos) = pending {
            let pressed = self.click_phase == 0;
            self.click_phase = if pressed { 1 } else { self.probe.borrow_mut().pending_click = None; 0 };
            return Ok(Some(PlatformEvent::PointerButton {
                window: WindowId::INVALID, button: kpui::platform::PointerButton::Primary, pressed, position: pos,
            }));
        }
        match step {
            0..=2 | 4 | 5 => Ok(Some(PlatformEvent::IdleTimeout)),
            3 => {
                let polls = { let mut p = self.probe.borrow_mut(); p.polls += 1; p.polls };
                if polls > 200 { return Ok(Some(PlatformEvent::WindowDestroyed { window: WindowId::INVALID })); }
                std::thread::sleep(std::time::Duration::from_millis(15));
                Ok(Some(PlatformEvent::WakeRequested))
            }
            _ => Ok(Some(PlatformEvent::WindowDestroyed { window: WindowId::INVALID })),
        }
    }
}

#[test]
fn live_app_runtime_gutter_right_click_opens_menu_fetches_blame_and_closes() {
    use crate::workbench_app::regions::{
        REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT, REGION_ROOT,
        REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionScopes,
    };
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("kode-w38b-e2e-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let git = |args: &[&str], author: &str, email: &str| {
        let out = std::process::Command::new("git").current_dir(&root).args(args).env("GIT_AUTHOR_NAME", author).env("GIT_AUTHOR_EMAIL", email).env("GIT_COMMITTER_NAME", author).env("GIT_COMMITTER_EMAIL", email).output().unwrap_or_else(|e| panic!("git: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-b", "main"], "Alice Dev", "alice@example.com");
    fs::write(root.join("demo.rs"), "pub fn alpha() {\n    let x = 1;\n}\n").unwrap_or_else(|e| panic!("w1: {e}"));
    git(&["add", "demo.rs"], "Alice Dev", "alice@example.com");
    git(&["commit", "--quiet", "-m", "feat: alpha"], "Alice Dev", "alice@example.com");
    fs::write(root.join("demo.rs"), "pub fn alpha() {\n    let x = 1;\n}\npub fn beta() {}\n").unwrap_or_else(|e| panic!("w2: {e}"));
    git(&["add", "demo.rs"], "Bob Eng", "bob@example.com");
    git(&["commit", "--quiet", "-m", "feat: beta"], "Bob Eng", "bob@example.com");

    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("demo.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let scopes_cell = Rc::new(std::cell::Cell::new(None));
    let inner = crate::workbench_app::WorkbenchApp::new(Rc::new(RefCell::new(wb)), &kode_core::WorkbenchSettings::default())
        .with_regions(Rc::clone(&scopes_cell), std::sync::Arc::new(RegionEmitCounters::default()));
    let probe = Rc::new(RefCell::new(LiveGutterState::default()));
    let mut rt = kpui::prelude::AppRuntime::new(
        LiveGutterApp { inner, probe: Rc::clone(&probe) },
        LiveGutterHost { probe: Rc::clone(&probe), click_phase: 0 },
    ).unwrap_or_else(|e| panic!("rt: {e}"));
    let mk = |rt: &mut kpui::prelude::AppRuntime<LiveGutterApp, LiveGutterHost>, r| { let s = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}")); rt.bind_region(r, s).unwrap_or_else(|e| panic!("bind: {e}")); s };
    let scopes = RegionScopes {
        root: mk(&mut rt, REGION_ROOT), topbar: mk(&mut rt, REGION_TOPBAR), left: mk(&mut rt, REGION_LEFT), editor: mk(&mut rt, REGION_EDITOR),
        bottom: mk(&mut rt, REGION_BOTTOM), right: mk(&mut rt, REGION_RIGHT), status: mk(&mut rt, REGION_STATUS), overlay: mk(&mut rt, REGION_OVERLAY),
    };
    scopes_cell.set(Some(scopes));
    rt.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("init frame: {e}"));
    let _ = rt.run_until_close();
    rt.rebuild_frame().unwrap_or_else(|e| panic!("final frame: {e}"));
    let p = probe.borrow();
    assert!(p.primary_click_hit_kept, "primary press inside gutter menu must keep card mounted until pointer-up");
    assert!(p.gutter_rclick_invalidated_overlay, "right-clicking gutter dx=18 must invalidate REGION_OVERLAY");
    assert!(p.fold_rclick_opened_gutter_menu, "right-clicking fold slot must open gutter menu");
    assert!(p.saw_annotate_item, "gutter menu must emit Annotate with Git Blame");
    assert!(p.blame_wake_invalidated_editor, "async blame completion must invalidate REGION_EDITOR: {p:?}");
    assert!((p.blame_cell_width - BLAME_GUTTER_WIDTH_PX).abs() < 1.0, "got {}", p.blame_cell_width);
    assert!(p.blame_labels_seen.iter().any(|l| l.contains("Alice Dev")) && p.blame_labels_seen.iter().any(|l| l.contains("Bob Eng")), "blame: {:?}", p.blame_labels_seen);
    assert!(p.saw_close_item, "right-clicking blame gutter must emit Close Annotations");
    let st = rt.state().unwrap_or_else(|e| panic!("state: {e}"));
    assert!(!st.0.shell.w6.blame_visible && st.0.shell.w6.blame_lines.is_empty(), "Close Annotations must clear blame");
    let slots = rt.kernel().committed_scope_slots(scopes.editor).unwrap_or(&[]);
    assert!(!slots.iter().enumerate().any(|(i, _)| rt.kernel().committed_a11y(scopes.editor, i as u32).is_some_and(|(r, n)| r == SemanticRole::Button && n.starts_with("Blame "))));
    drop(p); let _ = st; drop(rt); let _ = fs::remove_dir_all(&root);
}
