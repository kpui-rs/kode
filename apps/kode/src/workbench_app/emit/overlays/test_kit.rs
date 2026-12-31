// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "Shared overlay unit-test harness helpers consumed across overlay test modules."
)]

//! Shared unit-test fixtures for overlay emitters, reusing `crate::test_support` primitives.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kode_core::WorkbenchSettings;
use kpui::host::RuntimeHost;
use kpui::kernel::Kernel;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Px, ScaleFactor, ScopeId,
    SemanticRole, Size, SlotWriter, ValueState, WindowId,
};
use kpui::runtime::{CommittedFrameInput, DerivedFrameSnapshot, FramePipeline};
use kpui::types::{DevicePx, Rect};

pub(crate) use crate::test_support::{EventQueueHost, TempWorkspace, run_git};

use crate::fixture::WorkbenchSession;
use crate::fixture::host::HitTestHostExt;
use crate::workbench_app::chrome::{ChromeStyles, EditorFontTier, ThemeStyleSets};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::model::WorkbenchView;
use crate::workbench_app::regions::{
    REGION_BOTTOM, REGION_OVERLAY, RegionEmitCounters, RegionScopes,
};
use crate::workbench_app::shell_state::{PathInterner, ShellState};
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::emit::common::RenderContext;

/// Projects a snapshot of the committed frame for layout bounds and alignment checks.
pub(crate) fn project_snapshot<H: HitTestHostExt>(
    session: &mut WorkbenchSession<H>,
    viewport: Size<Px>,
    label: &str,
) -> DerivedFrameSnapshot {
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild {label}: {e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let scopes = session.scopes.all();
    let palette = {
        let c = state.0.controller.borrow();
        crate::workbench_app::theme::active_palette_for_state(&c, &state.0)
    };
    let input = CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        viewport,
        ScaleFactor::STANDARD_1X,
    );
    FramePipeline::default()
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("snapshot {label}: {e}"))
}

/// Builds a map from semantic `NodeKey` to snapped device bounds inside `scope`.
pub(crate) fn bounds_map(
    snapshot: &DerivedFrameSnapshot,
    kernel: &Kernel,
    scope: ScopeId,
) -> HashMap<NodeKey, Rect<DevicePx>> {
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    let mut map = HashMap::with_capacity(slots.len());
    for (idx, slot) in slots.iter().enumerate() {
        if let Some(id) = kernel.committed_scope_node_id(scope, idx)
            && let Some((_, rect)) = snapshot.snapped_bounds().iter().find(|(nid, _)| *nid == id)
        {
            map.insert(slot.key, *rect);
        }
    }
    map
}

/// Collects all accessible names in `scope` matching `role`.
pub(crate) fn a11y_names(kernel: &Kernel, scope: ScopeId, role: SemanticRole) -> Vec<String> {
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    (0..slots.len())
        .filter_map(|idx| {
            let (r, name) = kernel.committed_a11y(scope, idx as u32)?;
            (r == role).then(|| name.to_owned())
        })
        .collect()
}

/// Builds a blank `RenderContext` for isolated overlay emission tests.
pub(crate) fn empty_render_context<'a>(
    styles: &'a ChromeStyles,
    editor_font_tier: &'a EditorFontTier,
    routes: &'a WorkbenchRoutes,
    view: &'a WorkbenchView,
    shell: &'a ShellState,
    paths: &'a RefCell<PathInterner>,
    viewport: Size<Px>,
) -> RenderContext<'a> {
    RenderContext {
        styles,
        editor_font_tier,
        routes,
        view,
        shell,
        paths,
        viewport,
        drawer: crate::workbench_app::shell_state::DrawerMode::Split,
        diff_toolbar: false,
        left_visible: true,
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
    }
}

/// Opens a settings-configured `WorkbenchSession` at `1280x820` backed by `TempWorkspace`.
pub(crate) fn open_settings_session(
    tag: &str,
    settings_jsonc: &str,
    viewport: Size<Px>,
) -> (TempWorkspace, std::path::PathBuf, WorkbenchSession<HeadlessHost>) {
    let ws = TempWorkspace::new(tag);
    let settings_path = ws.write("settings.jsonc", settings_jsonc);
    let settings = crate::workbench_app::shell_state::SettingsState::load_from_startup_path(&settings_path);
    let session = crate::fixture::create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(viewport),
        ws.path(),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    (ws, settings_path, session)
}

/// Minimal app wrapper mounting `bottom` and `overlay` scopes onto `WorkbenchApp`.
pub(crate) struct RegionOverlayApp {
    pub(crate) inner: WorkbenchApp,
    pub(crate) init_fn: Option<fn(&mut WorkbenchState)>,
}

impl Application for RegionOverlayApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        if let Some(init) = self.init_fn {
            init(&mut state.0);
        }
        state
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

/// Mounts a `RegionOverlayApp` with live `bottom` and `overlay` scopes bound.
pub(crate) fn mount_region_overlay_app(
    tag: &str,
    viewport: Size<Px>,
    setup_controller: impl FnOnce(&mut KodeWorkbench),
    init_state: Option<fn(&mut WorkbenchState)>,
) -> (
    TempWorkspace,
    AppRuntime<RegionOverlayApp, HeadlessHost>,
    Rc<RefCell<KodeWorkbench>>,
    ScopeId,
    ScopeId,
) {
    let ws = TempWorkspace::new(tag);
    let mut wb = KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("wb: {e}"));
    setup_controller(&mut wb);
    let controller = Rc::new(RefCell::new(wb));
    let scopes_cell = Rc::new(Cell::new(None));
    let app = RegionOverlayApp {
        inner: WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new())
            .with_host_context(viewport, Rc::new(Cell::new(viewport)), WindowId::INVALID)
            .with_regions(Rc::clone(&scopes_cell), Arc::new(RegionEmitCounters::default())),
        init_fn: init_state,
    };
    let mut runtime =
        AppRuntime::new(app, HeadlessHost::new(viewport)).unwrap_or_else(|e| panic!("rt: {e}"));
    let bottom = runtime.create_scope().unwrap_or_else(|e| panic!("bottom: {e}"));
    let overlay = runtime.create_scope().unwrap_or_else(|e| panic!("overlay: {e}"));
    runtime.bind_region(REGION_BOTTOM, bottom).unwrap_or_else(|e| panic!("bind bottom: {e}"));
    runtime.bind_region(REGION_OVERLAY, overlay).unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom,
        right: dummy,
        status: dummy,
        overlay,
    }));
    runtime.set_palette(crate::workbench_app::theme::palette_for_preset(
        crate::theme::KodeThemeId::default(),
    ));
    runtime.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    (ws, runtime, controller, bottom, overlay)
}

/// Minimal probe app for calling a single overlay emit function against registered `ThemeStyleSets`.
pub(crate) struct EmitProbeApp {
    pub(crate) inner: WorkbenchApp,
    pub(crate) styles: Option<ThemeStyleSets>,
    pub(crate) emit_fn:
        fn(&mut SlotWriter, &RenderContext<'_>, &WorkbenchState),
}

impl Application for EmitProbeApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        <WorkbenchApp as Application>::initial_state(&self.inner)
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.styles = Some(crate::workbench_app::chrome::register_styles(
            setup,
            Px(crate::workbench_app::chrome::tokens::CODE_FONT),
        )?);
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        _scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        let Some(style_sets) = self.styles.as_ref() else {
            return;
        };
        let styles = style_sets.get_preset_with_ui_font(crate::theme::KodeThemeId::KodeDark, 13);
        let tier = style_sets.editor_font_tier_preset(crate::theme::KodeThemeId::KodeDark, 14);
        let view = WorkbenchView::empty_adapter();
        let ctx = empty_render_context(
            &styles,
            tier,
            routes,
            &view,
            &state.0.shell,
            state.0.paths.as_ref(),
            Size::new(Px(1280.0), Px(820.0)),
        );
        (self.emit_fn)(writer, &ctx, &state.0);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

/// Runs a single overlay emit callback inside a headless `AppRuntime` and returns `(ws, rt, scope)`.
pub(crate) fn run_emit_probe(
    tag: &str,
    emit_fn: fn(&mut SlotWriter, &RenderContext<'_>, &WorkbenchState),
) -> (TempWorkspace, AppRuntime<EmitProbeApp, HeadlessHost>, ScopeId) {
    let ws = TempWorkspace::new(tag);
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("wb: {e}")),
    ));
    let inner = WorkbenchApp::new(controller, &WorkbenchSettings::new());
    let mut rt = AppRuntime::new(
        EmitProbeApp { inner, styles: None, emit_fn },
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
    )
    .unwrap_or_else(|e| panic!("rt: {e}"));
    let root = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    (ws, rt, root)
}

/// Ensures `RuntimeHost` stays imported for callers using custom hosts.
pub(crate) fn viewport_of<H: RuntimeHost>(host: &H) -> Size<Px> {
    host.viewport()
}

/// Mounts a seeded `SeededOverlayApp` against an existing controller and binds `REGION_OVERLAY`.
pub(crate) fn mount_seeded_overlay_with_host<H: RuntimeHost>(
    controller: Rc<RefCell<KodeWorkbench>>,
    host: H,
    seed: impl FnOnce(&mut WorkbenchState) + 'static,
) -> (AppRuntime<SeededOverlayApp, H>, ScopeId) {
    let scopes_cell = Rc::new(Cell::new(None));
    let inner = WorkbenchApp::new(controller, &WorkbenchSettings::new()).with_regions(
        Rc::clone(&scopes_cell),
        Arc::new(RegionEmitCounters::default()),
    );
    let app = SeededOverlayApp { inner, seed: RefCell::new(Some(Box::new(seed))) };
    let mut rt = AppRuntime::new(app, host).unwrap_or_else(|e| panic!("rt: {e}"));
    let scope = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.bind_region(REGION_OVERLAY, scope).unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(RegionScopes {
        root: dummy, topbar: dummy, left: dummy, editor: dummy,
        bottom: dummy, right: dummy, status: dummy, overlay: scope,
    }));
    rt.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    (rt, scope)
}

/// Mounts a seeded `SeededOverlayApp` against an existing controller and binds `REGION_OVERLAY`.
pub(crate) fn mount_seeded_overlay(
    controller: Rc<RefCell<KodeWorkbench>>,
    viewport: Size<Px>,
    seed: impl FnOnce(&mut WorkbenchState) + 'static,
) -> (AppRuntime<SeededOverlayApp, HeadlessHost>, ScopeId) {
    mount_seeded_overlay_with_host(controller, HeadlessHost::new(viewport), seed)
}

type SeedFn = Box<dyn FnOnce(&mut WorkbenchState)>;

/// Wrapper accepting any `FnOnce(&mut WorkbenchState)` seed closure for overlay snapshot tests.
pub(crate) struct SeededOverlayApp {
    inner: WorkbenchApp,
    seed: RefCell<Option<SeedFn>>,
}

impl Application for SeededOverlayApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        if let Some(seed) = self.seed.borrow_mut().take() {
            seed(&mut state.0);
        }
        state
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }

    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) {
        <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }

    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &kpui::platform::PlatformEvent,
        ctx: &kpui::prelude::EventCtx<'_>,
    ) -> kpui::Invalidation {
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
}

/// Minimal `RuntimeHost` backed by `kpui::platform::MockPlatformHost`.
#[derive(Debug)]
pub(crate) struct MockWindowHost {
    pub(crate) window_id: WindowId,
    pub(crate) viewport: Size<Px>,
    pub(crate) platform: kpui::platform::MockPlatformHost,
}

impl RuntimeHost for MockWindowHost {
    fn window_id(&self) -> Option<WindowId> { Some(self.window_id) }
    fn viewport(&self) -> Size<Px> { self.viewport }
    fn scale_factor(&self) -> ScaleFactor { ScaleFactor::STANDARD_1X }
    fn platform_host(&mut self) -> Option<&mut dyn kpui::platform::PlatformHost> { Some(&mut self.platform) }

    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl HitTestHostExt for MockWindowHost {}

/// Creates a `TempWorkspace` + `MockPlatformHost` window + `WorkbenchSession`.
pub(crate) fn open_mock_window_session(
    tag: &str,
    title: &str,
    viewport: Size<Px>,
    files: &[(&str, &str)],
) -> (TempWorkspace, kpui::platform::MockPlatformHost, WindowId, WorkbenchSession<MockWindowHost>) {
    use kpui::platform::{MockPlatformHost, PlatformHost, WindowConfig};
    let ws = TempWorkspace::new(tag);
    for (rel, body) in files {
        ws.write(rel, body);
    }
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new(title, viewport))
        .unwrap_or_else(|e| panic!("window create failed: {e}"));
    let host = MockWindowHost {
        window_id: window,
        viewport,
        platform: platform.clone(),
    };
    let session = crate::fixture::create_workbench_runtime(
        &WorkbenchSettings::new(),
        host,
        ws.path(),
        window,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    (ws, platform, window, session)
}

/// Polls async workbench services until `predicate` matches or `5s` elapse.
pub(crate) fn poll_services_until<H: HitTestHostExt>(
    session: &mut WorkbenchSession<H>,
    mut predicate: impl FnMut(&KodeWorkbench) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        let done = {
            let mut c = session.controller.borrow_mut();
            let _ = c.poll_async_services();
            predicate(&c)
        };
        if done {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
