// @author kongweiguang
//! End-to-end headless tests for per-pane hit-testing, IME lookup, focus click, and hover wheel.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::WorkbenchSettings;
use kode_editor::selection_gesture::PointerGestureModifiers;
use kpui::kernel::RegisterError;
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, CaptureRequest, EventCtx, FramePlan, HostCapabilities,
    HostError, LocalNodeKey, Point, Px, RuntimeHost, ScaleFactor, Size, SlotWriter, ValueState,
    WindowId,
};

use super::*;
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

#[derive(Default)]
struct SplitProbe {
    ran: bool,
    primary_hovered: Option<u32>,
    secondary_hovered: Option<u32>,
    primary_hit: Option<PaneHitResult>,
    secondary_hit: Option<PaneHitResult>,
    primary_ime: Option<Rect<Px>>,
    secondary_ime: Option<Rect<Px>>,
    primary_byte: Option<u64>,
    secondary_byte: Option<u64>,
    wheel_scrolled_primary: bool,
    focus_after_wheel: Option<EditorGroupId>,
    focus_after_click: Option<EditorGroupId>,
}

struct SplitProbeApp {
    inner: WorkbenchApp,
    probe: Rc<RefCell<SplitProbe>>,
}

impl Application for SplitProbeApp {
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
            run_split_probe(&mut state.0, ctx, &self.probe);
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
struct SplitTestHost {
    viewport: Size<Px>,
    idle_sent: bool,
}

impl RuntimeHost for SplitTestHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(WindowId::INVALID)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::default()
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
        if !self.idle_sent {
            self.idle_sent = true;
            return Ok(Some(PlatformEvent::IdleTimeout));
        }
        Ok(Some(PlatformEvent::WindowDestroyed {
            window: WindowId::INVALID,
        }))
    }
}

fn pane_center(ctx: &EventCtx<'_>, pane_id: u32) -> Option<Point<Px>> {
    let key = split::pane_surface_key(pane_id);
    let bounds = ctx.node_bounds(LocalNodeKey::semantic(key))?;
    Some(Point::new(
        Px(bounds.origin.x.0 + bounds.size.width.0 * 0.5),
        Px(bounds.origin.y.0 + 10.0),
    ))
}

fn run_split_probe(state: &mut WorkbenchState, ctx: &EventCtx<'_>, probe: &Rc<RefCell<SplitProbe>>) {
    let mut out = probe.borrow_mut();
    out.ran = true;
    let (Some(pt0), Some(pt1)) = (pane_center(ctx, 0), pane_center(ctx, 1)) else {
        return;
    };
    out.primary_hovered = resolve_hovered_pane_id(ctx, pt0, &[0, 1]);
    out.secondary_hovered = resolve_hovered_pane_id(ctx, pt1, &[0, 1]);
    let lines: Vec<u64> = (1..=40).collect();
    let panes = [(0, lines.as_slice()), (1, lines.as_slice())];
    out.primary_hit = resolve_pane_pointer_target(ctx, pt0, &panes);
    out.secondary_hit = resolve_pane_pointer_target(ctx, pt1, &panes);
    out.primary_ime = resolve_pane_ime_cursor_area(ctx, 0, 1, 0);
    out.secondary_ime = resolve_pane_ime_cursor_area(ctx, 1, 1, 0);
    let (v0, v1) = {
        let c = state.controller.borrow();
        let s = c.split_layout();
        (
            s.active_view_in(EditorGroupId::Primary),
            s.active_view_in(EditorGroupId::Secondary),
        )
    };
    if let (Some(v0), Some(h0)) = (v0, out.primary_hit) {
        out.primary_byte = resolve_doc_byte_for_view(state, v0, h0.target);
    }
    if let (Some(v1), Some(h1)) = (v1, out.secondary_hit) {
        out.secondary_byte = resolve_doc_byte_for_view(state, v1, h1.target);
    }
    // Secondary is currently focused; scrolling over Primary must not steal focus.
    out.wheel_scrolled_primary = handle_pane_wheel(state, 0, 5.0);
    out.focus_after_wheel = Some(state.controller.borrow().split_layout().active_group);
    // Clicking Primary transfers focus cleanly.
    if let Some(h0) = out.primary_hit {
        let mut ptr = PointerSelectionState::new();
        let _ = handle_pane_pointer_down(
            state,
            &mut ptr,
            100,
            pt0,
            PointerGestureModifiers {
                shift: false,
                alt: false,
            },
            h0,
        );
    }
    out.focus_after_click = Some(state.controller.borrow().split_layout().active_group);
}

#[test]
fn split_pane_hit_test_ime_hover_wheel_and_focus_click_work_across_panes() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-dd07-hit-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let mut body = String::new();
    for i in 1..=80 {
        body.push_str(&format!("let line_{i} = {i};\n"));
    }
    let _ = fs::write(dir.join("a.rs"), &body);
    let _ = fs::write(dir.join("b.rs"), &body);

    let settings = WorkbenchSettings::new().with_font_size_px(16.0);
    let controller = Rc::new(RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("controller init failed: {e}")),
    ));
    {
        let mut wb = controller.borrow_mut();
        let _ = wb.open_file("a.rs").unwrap_or_else(|e| panic!("{e}"));
        let _ = wb.open_file("b.rs").unwrap_or_else(|e| panic!("{e}"));
        let all_views = wb.registry_view_ids();
        assert!(all_views.len() >= 2);
        let (v_a, v_b) = (all_views[all_views.len() - 2], all_views[all_views.len() - 1]);
        wb.split_layout_mut()
            .open_view_in_group(EditorGroupId::Primary, v_a);
        wb.split_layout_mut()
            .open_view_in_group(EditorGroupId::Secondary, v_b);
        let _ = wb.focus_split_group(EditorGroupId::Secondary);
    }
    let host = SplitTestHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        idle_sent: false,
    };
    let scopes_cell = Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(Rc::clone(&controller), &settings).with_regions(
        Rc::clone(&scopes_cell),
        std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
    );
    let probe = Rc::new(RefCell::new(SplitProbe::default()));
    let mut rt = AppRuntime::new(
        SplitProbeApp {
            inner,
            probe: Rc::clone(&probe),
        },
        host,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let scope = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    let _ = rt.bind_region(crate::workbench_app::regions::REGION_EDITOR, scope);
    let d = kpui::types::ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: d,
        topbar: d,
        left: d,
        editor: scope,
        bottom: d,
        right: d,
        status: d,
        overlay: d,
    }));
    let _ = rt.rebuild_frame();
    let _ = rt.run_until_close();

    let res = probe.borrow();
    assert!(res.ran);
    assert_eq!(res.primary_hovered, Some(0));
    assert_eq!(res.secondary_hovered, Some(1));
    assert_eq!(res.primary_hit.map(|h| h.pane_id), Some(0));
    assert_eq!(res.secondary_hit.map(|h| h.pane_id), Some(1));
    assert!(res.primary_byte.is_some());
    assert!(res.secondary_byte.is_some());
    assert!(res.primary_ime.is_some());
    assert!(res.secondary_ime.is_some());
    assert!(res.wheel_scrolled_primary);
    assert_eq!(res.focus_after_wheel, Some(EditorGroupId::Secondary));
    assert_eq!(res.focus_after_click, Some(EditorGroupId::Primary));
    let _ = fs::remove_dir_all(&dir);
}
