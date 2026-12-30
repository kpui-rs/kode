// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal link-open and live editor secondary-click context menu tests.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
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
    let dir =
        std::env::temp_dir().join(format!("kode-w35-ptr-{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1(label: &str, eol: &str) {
    let dir = temp_dir(label);
    let content =
        format!("pub fn a() {{}}{eol}pub fn b() {{}}{eol}pub fn target_line_3() {{}}{eol}");
    fs::write(dir.join("src/lib.rs"), content).unwrap_or_else(|e| panic!("write lib.rs: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session =
        create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        let id = c
            .terminal_slot_mut()
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open terminal: {e}"));
        let line = "src/lib.rs:3:1";
        let mut delta = GridDelta::new(
            TerminalRevision::INITIAL,
            TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len() as u16, 8),
        )
        .with_full_repaint(true);
        let cells: Vec<TermCell> = line
            .chars()
            .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
            .collect();
        assert!(delta.push_dirty_row(0, &cells));
        assert!(
            c.terminal_slot_mut()
                .apply_mirror_delta_for_test(id, true, &delta)
        );
    }
    let byte_off = super::terminal_col_to_byte("src/lib.rs:3:1", 4);
    assert_eq!(byte_off, 4);
    let link = session
        .controller
        .borrow()
        .terminal_slot()
        .resolve_link_at(0, byte_off, 8);
    assert_eq!(
        link,
        Some(super::ResolvedLinkAction::OpenFile {
            relative_path: "src/lib.rs".to_string(),
            line: 3,
            col: 1,
        })
    );
    if let Some(super::ResolvedLinkAction::OpenFile {
        relative_path,
        line,
        col,
    }) = link
    {
        assert!(
            session
                .controller
                .borrow_mut()
                .open_file_at(&relative_path, line, col)
                .is_ok()
        );
    }
    let (ln, col_byte) = session
        .controller
        .borrow()
        .active_cursor_line_and_slice_byte()
        .unwrap_or_else(|| panic!("expected active cursor"));
    assert_eq!((ln, col_byte), (3, 0));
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
    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.inner.register(setup)
    }
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        self.inner.emit(state, routes, scope, writer);
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        WorkbenchApp::reducer()
    }
    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        if matches!(event, PlatformEvent::IdleTimeout) {
            let step = self.probe.borrow().step;
            let surface_key = LocalNodeKey::semantic(NodeKey::from_str("kode/editor/surface"));
            let click = ctx
                .node_bounds(surface_key)
                .map(|b| {
                    Point::new(
                        Px(b.origin.x.0 + b.size.width.0 * 0.5),
                        Px(b.origin.y.0 + (b.size.height.0 * 0.55).max(220.0)),
                    )
                })
                .unwrap_or_else(|| panic!("expected editor surface bounds in EventCtx"));
            let right_down = |position| PlatformEvent::PointerButton {
                window: WindowId::INVALID,
                button: PointerButton::Secondary,
                pressed: true,
                position,
            };
            match step {
                0 => {
                    let inv = self.inner.on_platform_event_with_ctx(state, &right_down(click), ctx);
                    let mut p = self.probe.borrow_mut();
                    p.step = 1;
                    p.first_pos = Some(click);
                    p.first_invalidated_overlay = inv.work_for(REGION_OVERLAY).is_some();
                    p.menu_after_first = state.0.shell.w6.editor_context_menu;
                    return inv;
                }
                1 => {
                    let click2 = Point::new(Px(click.x.0 + 40.0), Px(click.y.0 + 30.0));
                    let inv = self.inner.on_platform_event_with_ctx(state, &right_down(click2), ctx);
                    let mut p = self.probe.borrow_mut();
                    p.step = 2;
                    p.second_invalidated_overlay = inv.work_for(REGION_OVERLAY).is_some();
                    p.menu_after_second = state.0.shell.w6.editor_context_menu;
                    return inv;
                }
                2 => {
                    let inv = self.inner.on_platform_event_with_ctx(state, &right_down(click), ctx);
                    let mut p = self.probe.borrow_mut();
                    p.step = 3;
                    p.menu_after_reopen = state.0.shell.w6.editor_context_menu;
                    return inv;
                }
                3 => {
                    let esc = PlatformEvent::KeyInput {
                        window: WindowId::INVALID,
                        virtual_key: 0x1B,
                        pressed: true,
                        modifiers: 0,
                    };
                    let inv = self.inner.on_platform_event_with_ctx(state, &esc, ctx);
                    let mut p = self.probe.borrow_mut();
                    p.step = 4;
                    p.menu_after_escape = state.0.shell.w6.editor_context_menu;
                    return inv;
                }
                _ => {
                    let inv = self.inner.on_platform_event_with_ctx(state, &right_down(click), ctx);
                    let mut p = self.probe.borrow_mut();
                    p.step = 5;
                    return inv;
                }
            }
        }
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
}

#[derive(Debug)]
struct ScriptHost {
    viewport: Size<Px>,
    step: u8,
}

impl RuntimeHost for ScriptHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(WindowId::INVALID)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }
    fn present(&mut self, _plan: &FramePlan) -> Result<(), HostError> {
        Ok(())
    }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        if self.step < 5 {
            self.step += 1;
            return Ok(Some(PlatformEvent::IdleTimeout));
        }
        Ok(Some(PlatformEvent::WindowDestroyed {
            window: WindowId::INVALID,
        }))
    }
}

fn write_ctx_demo_plugin(dir: &std::path::Path) -> PathBuf {
    let user_plugins = dir.join("user-plugins");
    let plugin_dir = user_plugins.join("ctx-demo");
    fs::create_dir_all(&plugin_dir).unwrap_or_else(|e| panic!("mkdir plugin: {e}"));
    fs::write(
        plugin_dir.join("plugin.toml"),
        r#"schema_version = 1
id = "ctx-demo"
name = "Context Demo"
version = "1.0.0"
description = "Editor context menu test plugin"
author = "kongweiguang"
capabilities = ["ui.contribution", "commands.register"]

[[commands]]
id = "ctx-demo.inspect"
title = "Demo: Inspect"

[[context_menu_items]]
id = "ctx-demo.ctx.inspect"
menu = "editor"
command_id = "ctx-demo.inspect"
title = "Demo: Inspect"
group = "extensions"
order = 1
"#,
    )
    .unwrap_or_else(|e| panic!("write plugin.toml: {e}"));
    fs::write(dir.join("demo.rs"), "pub fn short() {}\n// line 2\n")
        .unwrap_or_else(|e| panic!("write demo.rs: {e}"));
    user_plugins
}

fn bind_all_region_scopes(rt: &mut AppRuntime<CtxProbeApp, ScriptHost>) -> (RegionScopes, ScopeId) {
    let root = rt.create_scope().unwrap_or_else(|e| panic!("root: {e}"));
    let topbar = rt.create_scope().unwrap_or_else(|e| panic!("topbar: {e}"));
    let left = rt.create_scope().unwrap_or_else(|e| panic!("left: {e}"));
    let editor = rt.create_scope().unwrap_or_else(|e| panic!("editor: {e}"));
    let bottom = rt.create_scope().unwrap_or_else(|e| panic!("bottom: {e}"));
    let right = rt.create_scope().unwrap_or_else(|e| panic!("right: {e}"));
    let status = rt.create_scope().unwrap_or_else(|e| panic!("status: {e}"));
    let overlay = rt.create_scope().unwrap_or_else(|e| panic!("overlay: {e}"));
    for (region, scope) in [
        (REGION_ROOT, root),
        (REGION_TOPBAR, topbar),
        (REGION_LEFT, left),
        (REGION_EDITOR, editor),
        (REGION_BOTTOM, bottom),
        (REGION_RIGHT, right),
        (REGION_STATUS, status),
        (REGION_OVERLAY, overlay),
    ] {
        rt.bind_region(region, scope)
            .unwrap_or_else(|e| panic!("bind: {e}"));
    }
    let _ = ALL_REGION_TOPICS;
    (
        RegionScopes {
            root,
            topbar,
            left,
            editor,
            bottom,
            right,
            status,
            overlay,
        },
        overlay,
    )
}

#[test]
fn right_click_on_empty_editor_canvas_opens_menu_with_plugin_item_and_invalidates_overlay() {
    let dir = temp_dir("editor-ctx");
    let user_plugins = write_ctx_demo_plugin(&dir);
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.plugin_service = PluginService::with_dirs(
        Some(user_plugins),
        None,
        &PluginConfigState::default(),
        false,
    );
    wb.open_file("demo.rs")
        .unwrap_or_else(|e| panic!("open demo.rs: {e}"));
    let controller = Rc::new(RefCell::new(wb));
    let scopes_cell = Rc::new(Cell::new(None));
    let inner = WorkbenchApp::new(controller, &WorkbenchSettings::default())
        .with_regions(Rc::clone(&scopes_cell), Arc::new(RegionEmitCounters::default()));
    let probe = Rc::new(RefCell::new(CtxProbe::default()));
    let mut rt = AppRuntime::new(
        CtxProbeApp {
            inner,
            probe: Rc::clone(&probe),
        },
        ScriptHost {
            viewport: Size::new(Px(1280.0), Px(820.0)),
            step: 0,
        },
    )
    .unwrap_or_else(|e| panic!("rt: {e}"));
    let (scopes, overlay) = bind_all_region_scopes(&mut rt);
    scopes_cell.set(Some(scopes));
    rt.dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("initial frame: {e}"));
    let _ = rt.run_until_close();
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("overlay frame: {e}"));
    let menu = NodeKey::from_str("kode/editor_menu/menu");
    let slots = rt.kernel().committed_scope_slots(overlay).unwrap_or(&[]);
    assert!(
        slots.iter().any(|s| s.key == menu.child(7)),
        "expected Format Document row in editor context menu"
    );
    let plugin_label = slots
        .iter()
        .find(|s| s.key == menu.child(200).child(2))
        .and_then(|s| rt.kernel().committed_text(overlay, s));
    assert_eq!(plugin_label, Some("Demo: Inspect"));

    rt.dispatch_message(WorkbenchMsg::EditorContextAction(
        EditorContextAction::PluginItem(0).encode(),
    ))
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
    assert_eq!(
        p.notice_after_plugin_click.as_deref(),
        Some("[ctx-demo] Demo: Inspect")
    );
    assert!(p.menu_after_reopen.is_some());
    assert_eq!(p.menu_after_escape, None);
    drop(p);
    drop(rt);
    let _ = fs::remove_dir_all(&dir);
}
