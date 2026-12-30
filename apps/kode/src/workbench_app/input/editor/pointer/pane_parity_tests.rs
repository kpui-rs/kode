// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end headless parity tests for split-pane right-click context menu, click-to-focus,
//! and independent mouse-wheel scrolling across both `Split Right` and `Split Down`.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::WorkbenchSettings;
use kpui::kernel::RegisterError;
use kpui::platform::{PlatformCommand, PlatformEvent, PointerButton};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, CaptureRequest, EventCtx, FramePlan, HostCapabilities,
    HostError, LocalNodeKey, Point, Px, RuntimeHost, ScaleFactor, SemanticRole, Size, SlotWriter,
    ValueState, WindowId,
};

use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::split_groups::{EditorGroupId, SplitAxisKind};
use crate::workbench_app::emit::editor::split;
use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::ActiveInput;

#[derive(Default)]
struct ParityProbe {
    ran: bool,
    primary_ctx_opened: bool,
    primary_ctx_group: Option<EditorGroupId>,
    secondary_ctx_opened: bool,
    secondary_ctx_group: Option<EditorGroupId>,
    secondary_empty_ctx_opened: bool,
    secondary_empty_ctx_group: Option<EditorGroupId>,
    focus_after_primary_click: Option<EditorGroupId>,
    focus_after_secondary_empty_click: Option<EditorGroupId>,
    wheel_p1_scrolled: (u64, u64),
    wheel_p1_focus: Option<EditorGroupId>,
    wheel_p2_scrolled: (u64, u64),
    wheel_p2_focus: Option<EditorGroupId>,
}

struct ParityApp {
    inner: WorkbenchApp,
    probe: Rc<RefCell<ParityProbe>>,
    menu_open_only: bool,
}

impl Application for ParityApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = crate::workbench_app::messages::WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, RegisterError> {
        self.inner.register(setup)
    }
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: kpui::types::ScopeId,
        writer: &mut SlotWriter,
    ) {
        self.inner.emit(state, routes, scope, writer);
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        WorkbenchApp::reducer()
    }
    fn on_viewport_changed(
        &mut self,
        state: &mut Self::State,
        viewport: Size<Px>,
        scale_factor: ScaleFactor,
    ) -> bool {
        self.inner
            .on_viewport_changed(state, viewport, scale_factor)
    }
    fn desired_palette(&self, state: &Self::State) -> Option<kpui::style::Palette> {
        self.inner.desired_palette(state)
    }
    fn on_platform_event(&mut self, state: &mut Self::State, event: &PlatformEvent) -> bool {
        self.inner.on_platform_event(state, event)
    }
    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        if matches!(event, PlatformEvent::IdleTimeout) && !self.probe.borrow().ran {
            if self.menu_open_only {
                let mut out = self.probe.borrow_mut();
                out.ran = true;
                if let Some(pt1) = pane_point(ctx, 1, 14.0) {
                    drop(out);
                    let ev = right_click(pt1);
                    let _ = self.inner.on_platform_event_with_ctx(state, &ev, ctx);
                    let mut out = self.probe.borrow_mut();
                    out.secondary_ctx_opened = state.0.shell.w6.editor_context_menu.is_some();
                    out.secondary_ctx_group =
                        Some(state.0.controller.borrow().split_layout().active_group);
                }
            } else {
                run_parity_sequence(&mut self.inner, state, ctx, &self.probe);
            }
        }
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
    fn on_pointer_capture_request(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> CaptureRequest {
        self.inner.on_pointer_capture_request(state, event, ctx)
    }
    fn take_platform_commands(
        &mut self,
        state: &mut Self::State,
        window: WindowId,
    ) -> Vec<PlatformCommand> {
        self.inner.take_platform_commands(state, window)
    }
}

#[derive(Debug)]
struct ParityHost {
    viewport: Size<Px>,
    idle_sent: bool,
    controls: Vec<kpui::host::SemanticControl>,
}

impl RuntimeHost for ParityHost {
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
    fn publish_accessibility_snapshot(
        &mut self,
        controls: &[kpui::host::SemanticControl],
    ) -> Result<(), HostError> {
        self.controls.clear();
        self.controls.extend_from_slice(controls);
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
        if !self.idle_sent {
            self.idle_sent = true;
            return Ok(Some(PlatformEvent::IdleTimeout));
        }
        Ok(Some(PlatformEvent::WindowDestroyed {
            window: WindowId::INVALID,
        }))
    }
}

fn pane_point(ctx: &EventCtx<'_>, pane_id: u32, dy: f32) -> Option<Point<Px>> {
    let bounds = ctx.node_bounds(LocalNodeKey::semantic(split::pane_surface_key(pane_id)))?;
    Some(Point::new(
        Px(bounds.origin.x.0 + bounds.size.width.0 * 0.5),
        Px(bounds.origin.y.0 + dy.min((bounds.size.height.0 - 8.0).max(4.0))),
    ))
}

fn right_click(pt: Point<Px>) -> PlatformEvent {
    PlatformEvent::PointerButton {
        window: WindowId::INVALID,
        button: PointerButton::Secondary,
        pressed: true,
        position: pt,
    }
}

fn left_click(pt: Point<Px>) -> PlatformEvent {
    PlatformEvent::PointerButton {
        window: WindowId::INVALID,
        button: PointerButton::Primary,
        pressed: true,
        position: pt,
    }
}

fn scroll_pair(state: &ValueState<WorkbenchState>) -> (u64, u64) {
    let c = state.0.controller.borrow();
    let s0 = c
        .visible_line_numbers_for_group(EditorGroupId::Primary)
        .first()
        .copied()
        .unwrap_or(1)
        .saturating_sub(1);
    let s1 = c
        .visible_line_numbers_for_group(EditorGroupId::Secondary)
        .first()
        .copied()
        .unwrap_or(1)
        .saturating_sub(1);
    (s0, s1)
}

fn run_parity_sequence(
    app: &mut WorkbenchApp,
    state: &mut ValueState<WorkbenchState>,
    ctx: &EventCtx<'_>,
    probe: &Rc<RefCell<ParityProbe>>,
) {
    let (Some(p0), Some(p1), Some(p1_empty)) = (
        pane_point(ctx, 0, 14.0),
        pane_point(ctx, 1, 14.0),
        pane_point(ctx, 1, 220.0),
    ) else {
        probe.borrow_mut().ran = true;
        return;
    };
    let mut out = ParityProbe {
        ran: true,
        ..ParityProbe::default()
    };
    // Secondary-click inside Primary focuses Primary and opens the editor context menu.
    let _ = app.on_platform_event_with_ctx(state, &right_click(p0), ctx);
    out.primary_ctx_opened = state.0.shell.w6.editor_context_menu.is_some();
    out.primary_ctx_group = Some(state.0.controller.borrow().split_layout().active_group);
    state.0.shell.w6.editor_context_menu = None;

    // Secondary-click inside Secondary focuses Secondary and opens the editor context menu.
    let _ = app.on_platform_event_with_ctx(state, &right_click(p1), ctx);
    out.secondary_ctx_opened = state.0.shell.w6.editor_context_menu.is_some();
    out.secondary_ctx_group = Some(state.0.controller.borrow().split_layout().active_group);
    state.0.shell.w6.editor_context_menu = None;

    // Left-click Primary switches focus back to Primary cleanly.
    let _ = app.on_platform_event_with_ctx(state, &left_click(p0), ctx);
    out.focus_after_primary_click = Some(state.0.controller.borrow().split_layout().active_group);

    // Left-click blank area inside Secondary switches focus to Secondary.
    let _ = app.on_platform_event_with_ctx(state, &left_click(p1_empty), ctx);
    out.focus_after_secondary_empty_click =
        Some(state.0.controller.borrow().split_layout().active_group);

    // Secondary-click blank area inside Secondary still opens the context menu.
    let _ = app.on_platform_event_with_ctx(state, &right_click(p1_empty), ctx);
    out.secondary_empty_ctx_opened = state.0.shell.w6.editor_context_menu.is_some();
    out.secondary_empty_ctx_group = Some(state.0.controller.borrow().split_layout().active_group);
    state.0.shell.w6.editor_context_menu = None;

    // Wheel over Primary scrolls ONLY Primary by 3 lines without stealing focus from Secondary.
    let _ = app.on_platform_event_with_ctx(
        state,
        &PlatformEvent::PointerMoved {
            window: WindowId::INVALID,
            position: p0,
        },
        ctx,
    );
    let _ = app.on_platform_event_with_ctx(
        state,
        &PlatformEvent::PointerWheel {
            window: WindowId::INVALID,
            delta: Point::new(Px(0.0), Px(-120.0)),
        },
        ctx,
    );
    out.wheel_p1_scrolled = scroll_pair(state);
    out.wheel_p1_focus = Some(state.0.controller.borrow().split_layout().active_group);

    // Wheel over Secondary scrolls ONLY Secondary by 3 lines without disturbing Primary.
    let _ = app.on_platform_event_with_ctx(
        state,
        &PlatformEvent::PointerMoved {
            window: WindowId::INVALID,
            position: p1,
        },
        ctx,
    );
    let _ = app.on_platform_event_with_ctx(
        state,
        &PlatformEvent::PointerWheel {
            window: WindowId::INVALID,
            delta: Point::new(Px(0.0), Px(-120.0)),
        },
        ctx,
    );
    out.wheel_p2_scrolled = scroll_pair(state);
    out.wheel_p2_focus = Some(state.0.controller.borrow().split_layout().active_group);

    *probe.borrow_mut() = out;
}

fn setup_split_runtime(
    axis: SplitAxisKind,
    menu_open_only: bool,
    dir: &std::path::Path,
) -> (
    AppRuntime<ParityApp, ParityHost>,
    Rc<RefCell<ParityProbe>>,
    kpui::types::ScopeId,
) {
    let settings = WorkbenchSettings::new().with_font_size_px(16.0);
    let controller = Rc::new(RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(dir)
            .unwrap_or_else(|e| panic!("controller init: {e}")),
    ));
    {
        let mut wb = controller.borrow_mut();
        let va = wb
            .open_file("alpha.rs")
            .unwrap_or_else(|e| panic!("open a: {e}"))
            .view_id();
        let vb = wb
            .open_file("beta.rs")
            .unwrap_or_else(|e| panic!("open b: {e}"))
            .view_id();
        wb.split_layout_mut()
            .open_view_in_group(EditorGroupId::Primary, va);
        wb.split_layout_mut()
            .open_view_in_group(EditorGroupId::Secondary, vb);
        wb.split_layout_mut().set_axis(axis);
        let _ = wb.focus_split_group(EditorGroupId::Secondary);
    }
    let host = ParityHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        idle_sent: false,
        controls: Vec::new(),
    };
    let scopes_cell = Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(Rc::clone(&controller), &settings).with_regions(
        Rc::clone(&scopes_cell),
        std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
    );
    let probe = Rc::new(RefCell::new(ParityProbe::default()));
    let mut rt = AppRuntime::new(
        ParityApp {
            inner,
            probe: Rc::clone(&probe),
            menu_open_only,
        },
        host,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    let editor_scope = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    let overlay_scope = rt.create_scope().unwrap_or_else(|e| panic!("overlay: {e}"));
    let _ = rt.bind_region(crate::workbench_app::regions::REGION_EDITOR, editor_scope);
    let _ = rt.bind_region(crate::workbench_app::regions::REGION_OVERLAY, overlay_scope);
    let d = kpui::types::ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: d,
        topbar: d,
        left: d,
        editor: editor_scope,
        bottom: d,
        right: d,
        status: d,
        overlay: overlay_scope,
    }));
    let _ = rt.rebuild_frame();
    (rt, probe, overlay_scope)
}

fn make_temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w18-parity-{label}-{}-{nanos}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    let mut a = String::new();
    let mut b = String::new();
    for i in 1..=80 {
        a.push_str(&format!("pub fn alpha_line_{i}() {{}}\n"));
        b.push_str(&format!("pub fn beta_line_{i}() {{}}\n"));
    }
    let _ = fs::write(dir.join("alpha.rs"), a);
    let _ = fs::write(dir.join("beta.rs"), b);
    dir
}

fn verify_axis_parity(axis: SplitAxisKind, label: &str) {
    let dir = make_temp_dir(label);
    let (mut rt, probe, _) = setup_split_runtime(axis, false, &dir);
    let _ = rt.run_until_close();
    let res = probe.borrow();
    assert!(res.ran, "{label}: probe must run");
    assert!(res.primary_ctx_opened, "{label}: primary right-click must open context menu");
    assert_eq!(res.primary_ctx_group, Some(EditorGroupId::Primary), "{label}: primary right-click must focus Primary");
    assert!(res.secondary_ctx_opened, "{label}: secondary right-click must open context menu");
    assert_eq!(res.secondary_ctx_group, Some(EditorGroupId::Secondary), "{label}: secondary right-click must focus Secondary");
    assert_eq!(res.focus_after_primary_click, Some(EditorGroupId::Primary), "{label}: left-click Primary must focus Primary");
    assert_eq!(res.focus_after_secondary_empty_click, Some(EditorGroupId::Secondary), "{label}: blank-area click in Secondary must focus Secondary");
    assert!(res.secondary_empty_ctx_opened, "{label}: blank-area right-click in Secondary must open menu");
    assert_eq!(res.secondary_empty_ctx_group, Some(EditorGroupId::Secondary), "{label}: blank-area right-click must focus Secondary");
    assert_eq!(res.wheel_p1_scrolled, (3, 0), "{label}: wheel over Primary must scroll only Primary by 3 lines");
    assert_eq!(res.wheel_p1_focus, Some(EditorGroupId::Secondary), "{label}: wheel over Primary must keep Secondary focused");
    assert_eq!(res.wheel_p2_scrolled, (3, 3), "{label}: wheel over Secondary must scroll only Secondary by 3 lines");
    assert_eq!(res.wheel_p2_focus, Some(EditorGroupId::Secondary), "{label}: wheel over Secondary must keep Secondary focused");
    drop(res);
    drop(rt);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn split_right_supports_context_menu_click_focus_and_independent_wheel() {
    verify_axis_parity(SplitAxisKind::Horizontal, "split-right");
}

#[test]
fn split_down_supports_context_menu_click_focus_and_independent_wheel() {
    verify_axis_parity(SplitAxisKind::Vertical, "split-down");
}

#[test]
fn split_secondary_context_menu_emits_items_and_select_all_targets_clicked_pane() {
    let dir = make_temp_dir("ctx-select-all");
    let (mut rt, probe, _) = setup_split_runtime(SplitAxisKind::Horizontal, true, &dir);
    let _ = rt.run_until_close();
    assert!(probe.borrow().secondary_ctx_opened);
    assert_eq!(probe.borrow().secondary_ctx_group, Some(EditorGroupId::Secondary));

    let _ = rt.rebuild_frame();
    let menu_items: Vec<&str> = rt
        .host()
        .controls
        .iter()
        .filter(|c| c.role == SemanticRole::MenuItem)
        .map(|c| c.name.as_str())
        .collect();
    for expected_key in [
        "editor-menu-cut",
        "editor-menu-copy",
        "editor-menu-paste",
        "editor-menu-select-all",
    ] {
        let lbl = crate::workbench_app::i18n::tr(expected_key);
        assert!(
            menu_items.iter().any(|item| item.contains(&lbl)),
            "missing menu item '{lbl}' in {menu_items:?}"
        );
    }

    let _ = rt.dispatch_message(WorkbenchMsg::EditorContextAction(
        EditorContextAction::SelectAll.encode(),
    ));
    let state = rt.state().unwrap_or_else(|e| panic!("state: {e}"));
    let selected = state
        .0
        .controller
        .borrow()
        .active_selected_text()
        .unwrap_or_default();
    assert!(selected.contains("beta_line_1") && selected.contains("beta_line_80"));
    assert!(!selected.contains("alpha_line_1"));
    assert_eq!(state.0.shell.w6.editor_context_menu, None);
    assert_eq!(state.0.shell.active_input, ActiveInput::Editor);
    drop(rt);
    let _ = fs::remove_dir_all(&dir);
}
