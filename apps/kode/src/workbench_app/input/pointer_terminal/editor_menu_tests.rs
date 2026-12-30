// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal link-open and live editor secondary-click context menu tests.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_core::plugins::PluginConfigState;
use kode_terminal::driver::TerminalTransport;
use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};
use kpui::host::{HeadlessHost, HostError, RuntimeHost};
use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, EventCtx, FramePlan, HostCapabilities, LocalNodeKey,
    NodeKey, Point, Px, ScaleFactor, Size, SlotWriter, ValueState,
};
use kpui::types::{ScopeId, WindowId};

use crate::fixture::create_workbench_runtime;
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{
    ALL_REGION_TOPICS, REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT,
    REGION_ROOT, REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionScopes,
};
use crate::workbench_app::services::plugin_service::PluginService;
use crate::workbench_app::shell_state::PanelId;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w35-ptr-{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1(label: &str, eol: &str) {
    let dir = temp_dir(label);
    let content = format!("pub fn a() {{}}{eol}pub fn b() {{}}{eol}pub fn target_line_3() {{}}{eol}");
    fs::write(dir.join("src/lib.rs"), content).unwrap_or_else(|e| panic!("write lib.rs: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session = create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        let id = c.terminal_slot_mut().open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open terminal: {e}"));
        let line = "src/lib.rs:3:1";
        let mut delta = GridDelta::new(
            TerminalRevision::INITIAL,
            TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len() as u16, 8),
        ).with_full_repaint(true);
        let cells: Vec<TermCell> = line.chars().map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0)).collect();
        assert!(delta.push_dirty_row(0, &cells));
        assert!(c.terminal_slot_mut().apply_mirror_delta_for_test(id, true, &delta));
    }
    assert_eq!(super::terminal_col_to_byte("src/lib.rs:3:1", 4), 4);
    let link = session.controller.borrow().terminal_slot().resolve_link_at(0, 4, 8);
    assert_eq!(link, Some(super::ResolvedLinkAction::OpenFile { relative_path: "src/lib.rs".into(), line: 3, col: 1 }));
    if let Some(super::ResolvedLinkAction::OpenFile { relative_path, line, col }) = link {
        assert!(session.controller.borrow_mut().open_file_at(&relative_path, line, col).is_ok());
    }
    assert_eq!(session.controller.borrow().active_cursor_line_and_slice_byte(), Some((3, 0)));
    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn terminal_link_opens_lf_and_crlf_files_at_exact_line_and_col() {
    verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1("lf", "\n");
    verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1("crlf", "\r\n");
}

#[derive(Default)]
struct CtxProbe {
    step: u8,
    first_pos: Option<Point<Px>>,
    first_invalidated_overlay: bool,
    second_invalidated_overlay: bool,
    menu_after_first: Option<(f32, f32)>,
    menu_after_second: Option<(f32, f32)>,
    menu_after_plugin_click: Option<(f32, f32)>,
    notice_after_plugin_click: Option<String>,
    menu_after_reopen: Option<(f32, f32)>,
    menu_after_escape: Option<(f32, f32)>,
}

struct CtxProbeApp {
    inner: WorkbenchApp,
    probe: Rc<RefCell<CtxProbe>>,
}

impl Application for CtxProbeApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;
    fn initial_state(&self) -> Self::State { self.inner.initial_state() }
    fn register(&mut self, setup: &mut AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> { self.inner.register(setup) }
    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) { self.inner.emit(state, routes, scope, writer); }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> { WorkbenchApp::reducer() }
    fn on_platform_event_with_ctx(&mut self, state: &mut Self::State, event: &PlatformEvent, ctx: &EventCtx<'_>) -> kpui::Invalidation {
        if matches!(event, PlatformEvent::IdleTimeout) {
            let step = self.probe.borrow().step;
            let click = ctx.node_bounds(LocalNodeKey::semantic(NodeKey::from_str("kode/editor/surface")))
                .map(|b| Point::new(Px(b.origin.x.0 + b.size.width.0 * 0.5), Px(b.origin.y.0 + (b.size.height.0 * 0.55).max(220.0))))
                .unwrap_or_else(|| panic!("expected editor surface bounds in EventCtx"));
            let rdown = |position| PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Secondary, pressed: true, position };
            let mut p = self.probe.borrow_mut();
            return match step {
                0 => {
                    let inv = self.inner.on_platform_event_with_ctx(state, &rdown(click), ctx);
                    p.step = 1; p.first_pos = Some(click);
                    p.first_invalidated_overlay = inv.work_for(REGION_OVERLAY).is_some();
                    p.menu_after_first = state.0.shell.w6.editor_context_menu; inv
                }
                1 => {
                    let c2 = Point::new(Px(click.x.0 + 40.0), Px(click.y.0 + 30.0));
                    let inv = self.inner.on_platform_event_with_ctx(state, &rdown(c2), ctx);
                    p.step = 2; p.second_invalidated_overlay = inv.work_for(REGION_OVERLAY).is_some();
                    p.menu_after_second = state.0.shell.w6.editor_context_menu; inv
                }
                2 => {
                    let inv = self.inner.on_platform_event_with_ctx(state, &rdown(click), ctx);
                    p.step = 3; p.menu_after_reopen = state.0.shell.w6.editor_context_menu; inv
                }
                3 => {
                    let esc = PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x1B, pressed: true, modifiers: 0 };
                    let inv = self.inner.on_platform_event_with_ctx(state, &esc, ctx);
                    p.step = 4; p.menu_after_escape = state.0.shell.w6.editor_context_menu; inv
                }
                _ => { p.step = 5; self.inner.on_platform_event_with_ctx(state, &rdown(click), ctx) }
            };
        }
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
}

#[derive(Debug)]
struct ScriptHost { viewport: Size<Px>, step: u8 }

impl RuntimeHost for ScriptHost {
    fn window_id(&self) -> Option<WindowId> { Some(WindowId::INVALID) }
    fn viewport(&self) -> Size<Px> { self.viewport }
    fn scale_factor(&self) -> ScaleFactor { ScaleFactor::STANDARD_1X }
    fn present(&mut self, _plan: &FramePlan) -> Result<(), HostError> { Ok(()) }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        if self.step < 5 { self.step += 1; return Ok(Some(PlatformEvent::IdleTimeout)); }
        Ok(Some(PlatformEvent::WindowDestroyed { window: WindowId::INVALID }))
    }
}

fn write_ctx_demo_plugin(dir: &std::path::Path) -> PathBuf {
    let user_plugins = dir.join("user-plugins");
    let plugin_dir = user_plugins.join("ctx-demo");
    fs::create_dir_all(&plugin_dir).unwrap_or_else(|e| panic!("mkdir plugin: {e}"));
    fs::write(
        plugin_dir.join("plugin.toml"),
        "schema_version = 1\nid = \"ctx-demo\"\nname = \"Context Demo\"\nversion = \"1.0.0\"\n\
         description = \"Editor context menu test plugin\"\nauthor = \"kongweiguang\"\n\
         capabilities = [\"ui.contribution\", \"commands.register\"]\n\n\
         [[commands]]\nid = \"ctx-demo.inspect\"\ntitle = \"Demo: Inspect\"\n\n\
         [[context_menu_items]]\nid = \"ctx-demo.ctx.inspect\"\nmenu = \"editor\"\n\
         command_id = \"ctx-demo.inspect\"\ntitle = \"Demo: Inspect\"\ngroup = \"extensions\"\norder = 1\n",
    ).unwrap_or_else(|e| panic!("write plugin.toml: {e}"));
    fs::write(dir.join("demo.rs"), "pub fn short() {}\n// line 2\n").unwrap_or_else(|e| panic!("write demo.rs: {e}"));
    user_plugins
}

fn bind_all_region_scopes<A: Application, H: RuntimeHost>(rt: &mut AppRuntime<A, H>) -> (RegionScopes, ScopeId) {
    let root = rt.create_scope().unwrap_or_else(|e| panic!("root: {e}"));
    let topbar = rt.create_scope().unwrap_or_else(|e| panic!("topbar: {e}"));
    let left = rt.create_scope().unwrap_or_else(|e| panic!("left: {e}"));
    let editor = rt.create_scope().unwrap_or_else(|e| panic!("editor: {e}"));
    let bottom = rt.create_scope().unwrap_or_else(|e| panic!("bottom: {e}"));
    let right = rt.create_scope().unwrap_or_else(|e| panic!("right: {e}"));
    let status = rt.create_scope().unwrap_or_else(|e| panic!("status: {e}"));
    let overlay = rt.create_scope().unwrap_or_else(|e| panic!("overlay: {e}"));
    for (region, scope) in [
        (REGION_ROOT, root), (REGION_TOPBAR, topbar), (REGION_LEFT, left), (REGION_EDITOR, editor),
        (REGION_BOTTOM, bottom), (REGION_RIGHT, right), (REGION_STATUS, status), (REGION_OVERLAY, overlay),
    ] {
        rt.bind_region(region, scope).unwrap_or_else(|e| panic!("bind: {e}"));
    }
    let _ = ALL_REGION_TOPICS;
    (RegionScopes { root, topbar, left, editor, bottom, right, status, overlay }, overlay)
}

#[test]
fn right_click_on_empty_editor_canvas_opens_menu_with_plugin_item_and_invalidates_overlay() {
    let dir = temp_dir("editor-ctx");
    let user_plugins = write_ctx_demo_plugin(&dir);
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.plugin_service = PluginService::with_dirs(Some(user_plugins), None, &PluginConfigState::default(), false);
    wb.open_file("demo.rs").unwrap_or_else(|e| panic!("open demo.rs: {e}"));
    let scopes_cell = Rc::new(Cell::new(None));
    let inner = WorkbenchApp::new(Rc::new(RefCell::new(wb)), &WorkbenchSettings::default())
        .with_regions(Rc::clone(&scopes_cell), Arc::new(RegionEmitCounters::default()));
    let probe = Rc::new(RefCell::new(CtxProbe::default()));
    let mut rt = AppRuntime::new(
        CtxProbeApp { inner, probe: Rc::clone(&probe) },
        ScriptHost { viewport: Size::new(Px(1280.0), Px(820.0)), step: 0 },
    ).unwrap_or_else(|e| panic!("rt: {e}"));
    let (scopes, overlay) = bind_all_region_scopes(&mut rt);
    scopes_cell.set(Some(scopes));
    rt.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("initial frame: {e}"));
    let _ = rt.run_until_close();
    rt.rebuild_frame().unwrap_or_else(|e| panic!("overlay frame: {e}"));
    let menu = NodeKey::from_str("kode/editor_menu/menu");
    let slots = rt.kernel().committed_scope_slots(overlay).unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == menu.child(7)));
    assert_eq!(
        slots.iter().find(|s| s.key == menu.child(200).child(2)).and_then(|s| rt.kernel().committed_text(overlay, s)),
        Some("Demo: Inspect")
    );
    rt.dispatch_message(WorkbenchMsg::EditorContextAction(EditorContextAction::PluginItem(0).encode()))
        .unwrap_or_else(|e| panic!("invoke plugin item: {e}"));
    let (after_click_menu, after_click_notice) = {
        let st = rt.state().unwrap_or_else(|e| panic!("{e}"));
        (st.0.shell.w6.editor_context_menu, st.0.shell.notice.clone())
    };
    let mut p = probe.borrow_mut();
    p.menu_after_plugin_click = after_click_menu;
    p.notice_after_plugin_click = after_click_notice;
    let click = p.first_pos.unwrap_or_else(|| panic!("no click recorded"));
    assert_eq!(p.menu_after_first, Some((click.x.0, click.y.0)));
    assert!(p.first_invalidated_overlay);
    assert_eq!(p.menu_after_second, Some((click.x.0 + 40.0, click.y.0 + 30.0)));
    assert!(p.second_invalidated_overlay);
    assert_eq!(p.menu_after_plugin_click, None);
    assert_eq!(p.notice_after_plugin_click.as_deref(), Some("[ctx-demo] Demo: Inspect"));
    assert!(p.menu_after_reopen.is_some());
    assert_eq!(p.menu_after_escape, None);
    drop(p);
    drop(rt);
    let _ = fs::remove_dir_all(&dir);
}

#[derive(Debug, Default)]
struct ClickProbe {
    target_child: u64,
    step: u8,
    kept_on_primary_down: bool,
    menu_after_click: Option<(f32, f32)>,
    queue: VecDeque<PlatformEvent>,
}

struct ClickMenuApp {
    inner: WorkbenchApp,
    probe: Rc<RefCell<ClickProbe>>,
}

impl Application for ClickMenuApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;
    fn initial_state(&self) -> Self::State { self.inner.initial_state() }
    fn register(&mut self, setup: &mut AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> { self.inner.register(setup) }
    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) { self.inner.emit(state, routes, scope, writer); }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> { WorkbenchApp::reducer() }
    fn on_platform_event_with_ctx(&mut self, state: &mut Self::State, event: &PlatformEvent, ctx: &EventCtx<'_>) -> kpui::Invalidation {
        if matches!(event, PlatformEvent::IdleTimeout) {
            let (step, child) = { let p = self.probe.borrow(); (p.step, p.target_child) };
            match step {
                0 => {
                    let b = ctx.node_bounds(LocalNodeKey::semantic(NodeKey::from_str("kode/editor/surface")))
                        .unwrap_or_else(|| panic!("editor surface bounds"));
                    let pos = Point::new(Px(b.origin.x.0 + 180.0), Px(b.origin.y.0 + 120.0));
                    let rdown = PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Secondary, pressed: true, position: pos };
                    self.probe.borrow_mut().step = 1;
                    return self.inner.on_platform_event_with_ctx(state, &rdown, ctx);
                }
                1 => {
                    let item = ctx.node_bounds(LocalNodeKey::semantic(NodeKey::from_str("kode/editor_menu/menu").child(child)))
                        .unwrap_or_else(|| panic!("menu item bounds for child {child}"));
                    let pos = Point::new(Px(item.origin.x.0 + item.size.width.0 * 0.5), Px(item.origin.y.0 + item.size.height.0 * 0.5));
                    let mut p = self.probe.borrow_mut();
                    p.queue.push_back(PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Primary, pressed: true, position: pos });
                    p.queue.push_back(PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Primary, pressed: false, position: pos });
                    p.step = 2;
                    return kpui::Invalidation::none();
                }
                _ => return kpui::Invalidation::none(),
            }
        }
        let inv = self.inner.on_platform_event_with_ctx(state, event, ctx);
        if matches!(event, PlatformEvent::PointerButton { button: PointerButton::Primary, pressed: true, .. }) {
            self.probe.borrow_mut().kept_on_primary_down = state.0.shell.w6.editor_context_menu.is_some();
        }
        inv
    }
}

#[derive(Debug)]
struct QueueHost { viewport: Size<Px>, probe: Rc<RefCell<ClickProbe>>, idle_left: u8 }

impl RuntimeHost for QueueHost {
    fn window_id(&self) -> Option<WindowId> { Some(WindowId::INVALID) }
    fn viewport(&self) -> Size<Px> { self.viewport }
    fn scale_factor(&self) -> ScaleFactor { ScaleFactor::STANDARD_1X }
    fn present(&mut self, _plan: &FramePlan) -> Result<(), HostError> { Ok(()) }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        if let Some(ev) = self.probe.borrow_mut().queue.pop_front() { return Ok(Some(ev)); }
        if self.idle_left > 0 { self.idle_left -= 1; return Ok(Some(PlatformEvent::IdleTimeout)); }
        Ok(Some(PlatformEvent::WindowDestroyed { window: WindowId::INVALID }))
    }
}

fn run_editor_menu_click(dir: &std::path::Path, file: &str, target_child: u64) -> (ClickProbe, String, bool, Option<String>, bool, Vec<String>) {
    let mut wb = KodeWorkbench::new(dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file(file).unwrap_or_else(|e| panic!("open {file}: {e}"));
    let scopes_cell = Rc::new(Cell::new(None));
    let inner = WorkbenchApp::new(Rc::new(RefCell::new(wb)), &WorkbenchSettings::default())
        .with_regions(Rc::clone(&scopes_cell), Arc::new(RegionEmitCounters::default()));
    let probe = Rc::new(RefCell::new(ClickProbe { target_child, ..ClickProbe::default() }));
    let mut rt = AppRuntime::new(
        ClickMenuApp { inner, probe: Rc::clone(&probe) },
        QueueHost { viewport: Size::new(Px(1280.0), Px(820.0)), probe: Rc::clone(&probe), idle_left: 4 },
    ).unwrap_or_else(|e| panic!("rt: {e}"));
    let (scopes, _) = bind_all_region_scopes(&mut rt);
    scopes_cell.set(Some(scopes));
    rt.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("initial frame: {e}"));
    let _ = rt.run_until_close();
    let st = rt.state().unwrap_or_else(|e| panic!("state: {e}"));
    let c = st.0.controller.borrow();
    let text = c.active_buffer_text().unwrap_or_default();
    let full_sel = c.active_selected_text().as_deref() == Some(text.as_str()) && !text.is_empty();
    let notice = st.0.shell.notice.clone();
    let picker_open = st.0.shell.w6.compare_branch.open;
    let branches = st.0.shell.w6.compare_branch.branches.iter().map(|b| b.label.clone()).collect();
    let kept = probe.borrow().kept_on_primary_down;
    let menu_after = st.0.shell.w6.editor_context_menu;
    drop(c);
    drop(rt);
    (ClickProbe { target_child, step: 0, kept_on_primary_down: kept, menu_after_click: menu_after, queue: VecDeque::new() }, text, full_sel, notice, picker_open, branches)
}

#[test]
fn editor_context_menu_primary_down_and_up_executes_select_all_format_and_compare_branch() {
    let dir = temp_dir("editor-ctx-clicks");
    fs::write(dir.join("compact.json"), r#"{"a":1,"b":[2,3]}"#).unwrap_or_else(|e| panic!("write json: {e}"));
    let git = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap_or_else(|e| panic!("git: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "Tester"]);
    git(&["config", "user.email", "tester@example.com"]);
    git(&["add", "-A"]);
    git(&["commit", "-m", "init"]);
    git(&["branch", "feature/demo"]);

    // 1. Select All (menu.child(4)) selects the entire buffer.
    let (p1, _, full_sel, _, _, _) = run_editor_menu_click(&dir, "compact.json", 4);
    assert!(p1.kept_on_primary_down, "Select All must stay mounted on primary-down");
    assert_eq!(p1.menu_after_click, None, "Select All must close menu on click");
    assert!(full_sel, "Select All must select the entire buffer");

    // 2. Format Document (menu.child(7)) pretty-prints JSON + emits toast notice.
    let (p2, formatted, _, notice, _, _) = run_editor_menu_click(&dir, "compact.json", 7);
    assert!(p2.kept_on_primary_down, "Format Document must stay mounted on primary-down");
    assert_eq!(p2.menu_after_click, None);
    assert!(formatted.contains('\n') && formatted.contains("\"a\": 1"), "got: {formatted:?}");
    assert!(notice.as_deref().is_some_and(|n| n.contains("Formatted compact.json")), "got: {notice:?}");

    // 3. Compare with Branch... (menu.child(9)) opens picker with main & feature/demo.
    let (p3, _, _, _, picker_open, branches) = run_editor_menu_click(&dir, "compact.json", 9);
    assert!(p3.kept_on_primary_down, "Compare with Branch must stay mounted on primary-down");
    assert_eq!(p3.menu_after_click, None);
    assert!(picker_open, "Compare with Branch picker must open");
    assert!(branches.iter().any(|b| b == "main") && branches.iter().any(|b| b == "feature/demo"), "branches: {branches:?}");

    let _ = fs::remove_dir_all(&dir);
}
