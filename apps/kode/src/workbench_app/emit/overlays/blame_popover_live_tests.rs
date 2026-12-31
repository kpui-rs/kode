// @author kongweiguang
#![deny(unsafe_code)]

//! Live `AppRuntime` pointer, re-click toggle, line switch, Escape, and scrim-close tests
//! for the interactive Git Blame commit popover.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_git::BlameLineInfo;
use kpui::host::{HostCapabilities, HostError, RuntimeHost};
use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, EventCtx, FramePlan, LocalNodeKey, NodeKey, Point, Px,
    ScaleFactor, Size, SlotWriter, ValueState, WindowId,
};

use super::*;
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::editor::blame_gutter::BLAME_CELL_CHILD_INDEX;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{
    REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT, REGION_ROOT,
    REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionScopes,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w56-blame-live-{label}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn run_git(dir: &Path, args: &[&str], author: &str, email: &str) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", author)
        .env("GIT_AUTHOR_EMAIL", email)
        .env("GIT_COMMITTER_NAME", author)
        .env("GIT_COMMITTER_EMAIL", email)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn init_two_commit_repo(dir: &Path, rel_file: &str) -> (String, String) {
    run_git(dir, &["init", "-b", "main"], "Alice Dev", "alice@example.com");
    fs::write(dir.join(rel_file), "pub fn one() -> i32 { 1 }\n").unwrap_or_else(|e| panic!("w1: {e}"));
    run_git(dir, &["add", rel_file], "Alice Dev", "alice@example.com");
    run_git(dir, &["commit", "--quiet", "-m", "feat: initial line"], "Alice Dev", "alice@example.com");
    let oid1 = run_git(dir, &["rev-parse", "HEAD"], "Alice Dev", "alice@example.com");
    fs::write(dir.join(rel_file), "pub fn one() -> i32 { 1 }\npub fn two() -> i32 { 2 }\n").unwrap_or_else(|e| panic!("w2: {e}"));
    run_git(dir, &["add", rel_file], "Bob Eng", "bob@example.com");
    run_git(dir, &["commit", "--quiet", "-m", "feat: add second line"], "Bob Eng", "bob@example.com");
    let oid2 = run_git(dir, &["rev-parse", "HEAD"], "Bob Eng", "bob@example.com");
    (oid1, oid2)
}

fn blame_entry(oid_hex: &str, author: &str, time: i64, summary: &str) -> BlameLineInfo {
    let oid = kode_git::parse_commit_oid(oid_hex)
        .unwrap_or_else(|e| panic!("oid: {e}"));
    BlameLineInfo {
        oid,
        author: Arc::from(author),
        author_time_secs: time,
        summary: Arc::from(summary),
    }
}

#[derive(Debug, Default)]
struct LiveBlameProbe {
    step: u8,
    opened_line1: bool,
    switched_line2: bool,
    toggled_closed: bool,
    kept_on_card_down: bool,
    esc_closed: bool,
    scrim_closed: bool,
}

struct LiveBlameApp {
    inner: WorkbenchApp,
    probe: Rc<RefCell<LiveBlameProbe>>,
}

impl Application for LiveBlameApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;
    fn initial_state(&self) -> Self::State { self.inner.initial_state() }
    fn register(&mut self, setup: &mut AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> { self.inner.register(setup) }
    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: kpui::types::ScopeId, writer: &mut SlotWriter) { self.inner.emit(state, routes, scope, writer); }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> { WorkbenchApp::reducer() }
    fn on_platform_event_with_ctx(&mut self, state: &mut Self::State, event: &PlatformEvent, ctx: &EventCtx<'_>) -> kpui::Invalidation {
        if matches!(event, PlatformEvent::IdleTimeout) {
            let lines_key = NodeKey::from_str("kode/editor/surface").child(10);
            let cell_pt = |ln: u64| {
                let row = kode_editor::visual_row_node_key(lines_key, ln, 0);
                let b = ctx.node_bounds(LocalNodeKey::semantic(row.child(BLAME_CELL_CHILD_INDEX)))
                    .unwrap_or_else(|| panic!("missing blame cell {ln}"));
                Point::new(Px(b.origin.x.0 + b.size.width.0 * 0.5), Px(b.origin.y.0 + b.size.height.0 * 0.5))
            };
            let down = |pos| PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Primary, pressed: true, position: pos };
            let step = self.probe.borrow().step;
            let inv = match step {
                0 => {
                    let i = self.inner.on_platform_event_with_ctx(state, &down(cell_pt(1)), ctx);
                    self.probe.borrow_mut().opened_line1 = current_blame_popover_line(&state.0) == Some(1);
                    i
                }
                1 => {
                    let i = self.inner.on_platform_event_with_ctx(state, &down(cell_pt(2)), ctx);
                    self.probe.borrow_mut().switched_line2 = current_blame_popover_line(&state.0) == Some(2);
                    i
                }
                2 => {
                    let card = ctx.node_bounds(LocalNodeKey::semantic(BLAME_POPOVER_CARD_KEY))
                        .unwrap_or_else(|| panic!("missing card bounds"));
                    let inside = Point::new(Px(card.origin.x.0 + 16.0), Px(card.origin.y.0 + 16.0));
                    let i = self.inner.on_platform_event_with_ctx(state, &down(inside), ctx);
                    self.probe.borrow_mut().kept_on_card_down = is_blame_popover_open(&state.0);
                    i
                }
                3 => {
                    let i = self.inner.on_platform_event_with_ctx(state, &down(cell_pt(2)), ctx);
                    self.probe.borrow_mut().toggled_closed = !is_blame_popover_open(&state.0);
                    i
                }
                4 => self.inner.on_platform_event_with_ctx(state, &down(cell_pt(1)), ctx),
                5 => {
                    let i = self.inner.on_platform_event_with_ctx(state, &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x1B, pressed: true, modifiers: 0 }, ctx);
                    self.probe.borrow_mut().esc_closed = !is_blame_popover_open(&state.0);
                    i
                }
                6 => self.inner.on_platform_event_with_ctx(state, &down(cell_pt(1)), ctx),
                7 => {
                    let i = self.inner.on_platform_event_with_ctx(state, &down(Point::new(Px(1100.0), Px(500.0))), ctx);
                    self.probe.borrow_mut().scrim_closed = !is_blame_popover_open(&state.0);
                    i
                }
                _ => kpui::Invalidation::none(),
            };
            self.probe.borrow_mut().step = step + 1;
            return inv;
        }
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
}

#[derive(Debug)]
struct LiveBlameHost(Rc<RefCell<LiveBlameProbe>>);

impl RuntimeHost for LiveBlameHost {
    fn window_id(&self) -> Option<WindowId> { Some(WindowId::INVALID) }
    fn viewport(&self) -> Size<Px> { Size::new(Px(1280.0), Px(820.0)) }
    fn scale_factor(&self) -> ScaleFactor { ScaleFactor::STANDARD_1X }
    fn present(&mut self, _plan: &FramePlan) -> Result<(), HostError> { Ok(()) }
    fn capabilities(&self) -> HostCapabilities { HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false } }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        if self.0.borrow().step <= 7 {
            Ok(Some(PlatformEvent::IdleTimeout))
        } else {
            Ok(Some(PlatformEvent::WindowDestroyed { window: WindowId::INVALID }))
        }
    }
}

#[test]
fn live_runtime_blame_click_switch_toggle_escape_and_scrim_close() {
    let root = temp_dir("runtime");
    let (oid1, oid2) = init_two_commit_repo(&root, "demo.rs");
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("demo.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let rev = wb.active_tab().map_or(0, |t| t.buffer().revision().raw());
    let scopes_cell = Rc::new(Cell::new(None));
    let inner = WorkbenchApp::new(Rc::new(RefCell::new(wb)), &WorkbenchSettings::default())
        .with_regions(Rc::clone(&scopes_cell), Arc::new(RegionEmitCounters::default()));
    let probe = Rc::new(RefCell::new(LiveBlameProbe::default()));
    let mut rt = AppRuntime::new(
        LiveBlameApp { inner, probe: Rc::clone(&probe) },
        LiveBlameHost(Rc::clone(&probe)),
    )
    .unwrap_or_else(|e| panic!("rt: {e}"));
    let mk = |rt: &mut AppRuntime<LiveBlameApp, LiveBlameHost>, r| {
        let s = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
        rt.bind_region(r, s).unwrap_or_else(|e| panic!("bind: {e}"));
        s
    };
    scopes_cell.set(Some(RegionScopes {
        root: mk(&mut rt, REGION_ROOT), topbar: mk(&mut rt, REGION_TOPBAR), left: mk(&mut rt, REGION_LEFT),
        editor: mk(&mut rt, REGION_EDITOR), bottom: mk(&mut rt, REGION_BOTTOM), right: mk(&mut rt, REGION_RIGHT),
        status: mk(&mut rt, REGION_STATUS), overlay: mk(&mut rt, REGION_OVERLAY),
    }));
    {
        let st = rt.state().unwrap_or_else(|e| panic!("state: {e}"));
        let lines = vec![
            (1, blame_entry(&oid1, "Alice Dev", 1_798_588_800, "feat: initial line"), 1_798_588_800),
            (2, blame_entry(&oid2, "Bob Eng", 1_798_588_800, "feat: add second line"), 1_798_588_800),
        ];
        st.0.shell.w6.git_gutter_sync.blame_store_for_test("demo.rs", rev, lines);
    }
    rt.dispatch_message(WorkbenchMsg::W10(
        crate::workbench_app::messages::chrome_layout::W10Msg::GutterPopupOp(
            crate::workbench_app::emit::overlays::gutter_menu::GutterMenuAction::AnnotateWithBlame.raw(),
        ),
    ))
    .unwrap_or_else(|e| panic!("annotate: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("init frame: {e}"));
    let _ = rt.run_until_close();
    let p = probe.borrow();
    assert!(p.opened_line1, "clicking line 1 blame cell must open popover");
    assert!(p.switched_line2, "clicking line 2 blame cell must switch popover");
    assert!(p.kept_on_card_down, "clicking inside popover card must keep it open until pointer-up");
    assert!(p.toggled_closed, "re-clicking line 2 blame cell must toggle popover closed");
    assert!(p.esc_closed, "Escape must close blame popover");
    assert!(p.scrim_closed, "clicking outside scrim must close blame popover");
    drop(p); drop(rt); let _ = fs::remove_dir_all(&root);
}
