// @author kongweiguang
#![deny(unsafe_code)]

//! Reusable headless event-loop harness for D6 mount-region isolation tests.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_terminal::driver::TerminalTransport;
use kpui::host::{HostCapabilities, HostError, RuntimeHost};
use kpui::platform::PlatformEvent;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, CaptureRequest, CloseDecision, EventCtx, FramePlan,
    HeadlessHost, LocalNodeKey, NodeKey, Px, Rect, ScaleFactor, Size, SlotWriter, ValueState,
    WindowId,
};
use kpui::types::ScopeId;

use crate::fixture::host::{HitTestHostExt, WorkbenchHost};
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{
    ALL_REGION_TOPICS, REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT,
    REGION_ROOT, REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionEmitCounts, RegionScopes,
    TOPIC_ALL,
};
use crate::workbench_app::shell_state::{PanelId, SettingsState};
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

static NEXT_D6_DIR: AtomicU64 = AtomicU64::new(1);

pub(super) struct Scratch {
    pub(super) dir: PathBuf,
}

impl Scratch {
    pub(super) fn new(label: &str) -> Self {
        let seq = NEXT_D6_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("kode-d6-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        fs::write(
            dir.join("src/main.rs"),
            "fn main() {\n    let x = 1;\n    let y = 2;\n    let z = x + y;\n}\n",
        )
        .unwrap_or_else(|e| panic!("write main.rs failed: {e}"));
        fs::write(dir.join("README.md"), "# D6 Test\n")
            .unwrap_or_else(|e| panic!("write readme: {e}"));
        Self { dir }
    }

    pub(super) fn init_git(&self) {
        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&self.dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
            assert!(out.status.success(), "git {args:?} failed");
        };
        run(&["init"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);
    }

    pub(super) fn session(&self) -> WorkbenchSession<HeadlessHost> {
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let settings = SettingsState::load_from_startup_path(&self.dir.join("settings.jsonc"));
        let mut session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            settings,
            host,
            &self.dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        session
            .controller
            .borrow_mut()
            .open_file("src/main.rs")
            .unwrap_or_else(|e| panic!("open main.rs: {e}"));
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("initial rebuild: {e}"));
        session.emit_counters.reset();
        session
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug)]
pub(super) struct QueueHost {
    pub(super) events: Rc<RefCell<VecDeque<PlatformEvent>>>,
    pub(super) viewport: Size<Px>,
}

impl RuntimeHost for QueueHost {
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }
    fn present(&mut self, _: &FramePlan) -> Result<(), HostError> {
        Ok(())
    }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::default()
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        Ok(self.events.borrow_mut().pop_front())
    }
}
impl HitTestHostExt for QueueHost {}

pub(super) fn dispatch_and_count(
    session: &mut WorkbenchSession<HeadlessHost>,
    msg: WorkbenchMsg,
) -> RegionEmitCounts {
    session.emit_counters.reset();
    session
        .dispatch_message(msg)
        .unwrap_or_else(|e| panic!("dispatch failed: {e}"));
    session.emit_counters.snapshot()
}

pub(super) fn open_loopback_terminal<H: HitTestHostExt>(session: &mut WorkbenchSession<H>) {
    {
        let mut wb = session.controller.borrow_mut();
        let _ = wb
            .terminal_slot_mut()
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open loopback terminal: {e}"));
        wb.terminal_slot_mut().resize_active(80, 14);
    }
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    let _ = session.runtime.rebuild_frame();
    session.emit_counters.reset();
}

pub(super) fn bind_eight_scopes<A: Application>(
    rt: &mut AppRuntime<A, WorkbenchHost<QueueHost>>,
    scopes_cell: &Rc<Cell<Option<RegionScopes>>>,
) -> RegionScopes {
    let mut next = || rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    let scopes = RegionScopes {
        root: next(),
        topbar: next(),
        left: next(),
        editor: next(),
        bottom: next(),
        right: next(),
        status: next(),
        overlay: next(),
    };
    for (region, scope) in [
        (REGION_ROOT, scopes.root),
        (REGION_TOPBAR, scopes.topbar),
        (REGION_LEFT, scopes.left),
        (REGION_EDITOR, scopes.editor),
        (REGION_BOTTOM, scopes.bottom),
        (REGION_RIGHT, scopes.right),
        (REGION_STATUS, scopes.status),
        (REGION_OVERLAY, scopes.overlay),
    ] {
        rt.bind_region(region, scope)
            .unwrap_or_else(|e| panic!("bind: {e}"));
    }
    for (region, topic) in ALL_REGION_TOPICS {
        rt.subscribe_region(region, &[topic, TOPIC_ALL])
            .unwrap_or_else(|e| panic!("sub: {e}"));
    }
    scopes_cell.set(Some(scopes));
    scopes
}

pub(super) type CapturedBounds = Vec<(&'static str, Option<Rect<Px>>)>;
pub(super) type SettledRunResult = (RegionEmitCounts, Rc<RefCell<KodeWorkbench>>, CapturedBounds);

/// Wraps `WorkbenchApp` to settle frame 0 geometry before measuring isolated event emits.
pub(super) struct ProbeApp {
    inner: WorkbenchApp,
    counters: Arc<RegionEmitCounters>,
    settled: bool,
    pub(super) captured: Rc<RefCell<CapturedBounds>>,
    capture_bounds: bool,
}

impl Application for ProbeApp {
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
    fn on_close_requested(&mut self, state: &mut Self::State, window: WindowId) -> CloseDecision {
        self.inner.on_close_requested(state, window)
    }
    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        if self.capture_bounds && matches!(event, PlatformEvent::IdleTimeout) {
            let mut out = self.captured.borrow_mut();
            for key in [
                "kode/topbar",
                "kode/dock/left",
                "kode/editor/surface",
                "kode/bottom",
                "kode/statusbar",
            ] {
                out.push((
                    key,
                    ctx.node_bounds(LocalNodeKey::semantic(NodeKey::from_str(key))),
                ));
            }
        }
        let inv = self.inner.on_platform_event_with_ctx(state, event, ctx);
        if matches!(event, PlatformEvent::IdleTimeout) && !self.settled {
            self.settled = true;
            self.counters.reset();
            return kpui::Invalidation::none();
        }
        inv
    }
    fn on_pointer_capture_request(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> CaptureRequest {
        self.inner.on_pointer_capture_request(state, event, ctx)
    }
}

/// Runs `events` after settling frame 0 and returns exact per-region emit counts.
pub(super) fn run_settled_events(
    scratch: &Scratch,
    capture_bounds: bool,
    setup: impl FnOnce(&mut AppRuntime<ProbeApp, WorkbenchHost<QueueHost>>, &Rc<RefCell<KodeWorkbench>>),
    events: Vec<PlatformEvent>,
) -> SettledRunResult {
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&scratch.dir).unwrap_or_else(|e| panic!("wb: {e}")),
    ));
    controller
        .borrow_mut()
        .open_file("src/main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut queue_vec = VecDeque::with_capacity(events.len() + 2);
    queue_vec.push_back(PlatformEvent::IdleTimeout);
    queue_vec.extend(events);
    queue_vec.push_back(PlatformEvent::WindowDestroyed {
        window: WindowId::INVALID,
    });
    let queue = Rc::new(RefCell::new(queue_vec));
    let host = WorkbenchHost::new(
        QueueHost {
            events: Rc::clone(&queue),
            viewport: Size::new(Px(1280.0), Px(820.0)),
        },
        WindowId::INVALID,
    );
    let scopes_cell = Rc::new(Cell::new(None));
    let counters = Arc::new(RegionEmitCounters::default());
    let captured = Rc::new(RefCell::new(Vec::new()));
    let inner = WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new())
        .with_host_context(host.viewport(), host.viewport_share(), WindowId::INVALID)
        .with_regions(Rc::clone(&scopes_cell), Arc::clone(&counters));
    let app = ProbeApp {
        inner,
        counters: Arc::clone(&counters),
        settled: false,
        captured: Rc::clone(&captured),
        capture_bounds,
    };
    let mut rt = AppRuntime::new(app, host).unwrap_or_else(|e| panic!("rt: {e}"));
    let _ = bind_eight_scopes(&mut rt, &scopes_cell);
    setup(&mut rt, &controller);
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    counters.reset();
    rt.run_until_close().unwrap_or_else(|e| panic!("loop: {e}"));
    let bounds = captured.borrow().clone();
    (counters.snapshot(), controller, bounds)
}

pub(super) fn controller_has_marker(controller: &Rc<RefCell<KodeWorkbench>>, marker: &str) -> bool {
    let mut wb = controller.borrow_mut();
    let _ = wb.terminal_slot_mut().poll_deltas();
    wb.terminal_slot()
        .screen_view(14)
        .lines
        .iter()
        .any(|l| l.contains(marker))
}
