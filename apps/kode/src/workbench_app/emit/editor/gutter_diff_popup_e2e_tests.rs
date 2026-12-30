// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end `AppRuntime` + `EventCtx` pointer-down/up tests for the inline Git gutter diff popover.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kpui::host::{HostError, RuntimeHost};
use kpui::platform::{PlatformCommand, PlatformEvent, PointerButton};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, CaptureRequest, EventCtx, FramePlan, HostCapabilities,
    LocalNodeKey, NodeKey, Point, Px, ScaleFactor, Size, SlotWriter, ValueState,
};
use kpui::types::{ScopeId, WindowId};

use super::super::gutter_diff;
use super::{GUTTER_DIFF_POPUP_CARD_KEY, GUTTER_DIFF_POPUP_SCRIM_KEY};
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::i18n::set_app_locale;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{
    ALL_REGION_TOPICS, REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT,
    REGION_ROOT, REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionScopes,
};
use crate::workbench_app::services::notifications::ToastSeverity;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

const MOD_HEAD: &str = "struct Payment {\n    amount: i32,\n}\nimpl Payment {\n    fn valid(&self) -> bool {\n        self.amount > 0\n    }\n}\n";
const MOD_WT: &str = "struct Payment {\n    amount: i32,\n}\nimpl Payment {\n    fn valid(&self) -> bool {\n        self.amount >= 42\n    }\n}\n";

#[derive(Debug, Default)]
struct Probe {
    steps: Vec<ClickStep>,
    step_idx: usize,
    queue: VecDeque<PlatformEvent>,
    kept_on_down: Vec<bool>,
    down_capture: Vec<CaptureRequest>,
    observed_hunks: Vec<Option<usize>>,
    hit_keys: Vec<Option<NodeKey>>,
    selection_after_gutter_click: Option<String>,
    popup_after_gutter_click: Option<usize>,
    editor_text_after_revert: Option<String>,
    popup_after_revert: Option<usize>,
    hunks_after_revert: Option<usize>,
    dirty_after_revert: bool,
    success_toast_after_revert: bool,
    editor_emits_before_click: u64,
    overlay_emits_before_click: u64,
    editor_emits_after_click: u64,
    overlay_emits_after_click: u64,
    disk_after_save: Option<String>,
}

#[derive(Clone, Copy, Debug)]
enum ClickStep {
    PollGutter,
    ClickGutterBar(u64),
    HeaderChild(u64),
    OpenFirstHunk,
    RecordHunk,
    ScrimOutside,
    CaptureRevertState,
    SendKey(u32, u16),
    CaptureDiskAfterSave,
}

struct ProbeApp {
    inner: WorkbenchApp,
    probe: Rc<RefCell<Probe>>,
    counters: Arc<RegionEmitCounters>,
}

impl ProbeApp {
    fn run_probe_step(&self, step: ClickStep, state: &mut ValueState<WorkbenchState>, ctx: &EventCtx<'_>) -> kpui::Invalidation {
        match step {
            ClickStep::PollGutter => {
                let _ = gutter_diff::poll_gutter_async(&mut state.0);
                assert!(state.0.shell.w6.git_gutter.as_ref().is_some_and(|s| !s.hunks().is_empty()), "expected gutter hunks");
                kpui::Invalidation::all()
            }
            ClickStep::ClickGutterBar(line) => {
                let bar = kode_editor::visual_row_node_key(NodeKey::from_str("kode/editor/surface").child(10), line, 0).child(7).child(1);
                let rect = ctx.node_bounds(LocalNodeKey::semantic(bar))
                    .unwrap_or_else(|| panic!("missing bounds for gutter bar on line {line}"));
                let pos = Point::new(Px(rect.origin.x.0 + rect.size.width.0 * 0.5), Px(rect.origin.y.0 + rect.size.height.0 * 0.5));
                push_click(&mut self.probe.borrow_mut().queue, pos);
                kpui::Invalidation::none()
            }
            ClickStep::OpenFirstHunk => {
                let _ = gutter_diff::poll_gutter_async(&mut state.0);
                assert!(state.0.shell.w6.git_gutter.as_ref().is_some_and(|s| !s.hunks().is_empty()), "expected gutter hunks");
                state.0.shell.w6.gutter_popup_hunk = Some(0);
                kpui::Invalidation::all()
            }
            ClickStep::RecordHunk => {
                self.probe.borrow_mut().observed_hunks.push(state.0.shell.w6.gutter_popup_hunk);
                kpui::Invalidation::none()
            }
            ClickStep::HeaderChild(child) => {
                let mut p = self.probe.borrow_mut();
                if p.popup_after_gutter_click.is_none() {
                    p.popup_after_gutter_click = state.0.shell.w6.gutter_popup_hunk;
                    p.selection_after_gutter_click = state.0.controller.borrow().active_selected_text();
                }
                let rect = ctx.node_bounds(LocalNodeKey::semantic(GUTTER_DIFF_POPUP_CARD_KEY.child(1).child(child)))
                    .unwrap_or_else(|| panic!("missing bounds for header child {child}"));
                let pos = Point::new(Px(rect.origin.x.0 + rect.size.width.0 * 0.5), Px(rect.origin.y.0 + rect.size.height.0 * 0.5));
                let counts = self.counters.snapshot();
                p.hit_keys.push(ctx.hit_test(pos).map(|h| h.local_key().key));
                p.editor_emits_before_click = counts.editor;
                p.overlay_emits_before_click = counts.overlay;
                push_click(&mut p.queue, pos);
                kpui::Invalidation::none()
            }
            ClickStep::ScrimOutside => {
                let card = ctx.node_bounds(LocalNodeKey::semantic(GUTTER_DIFF_POPUP_CARD_KEY))
                    .unwrap_or_else(|| panic!("missing card bounds"));
                let pos = Point::new(Px(card.origin.x.0 + card.size.width.0 + 30.0), Px(card.origin.y.0 + 16.0));
                push_click(&mut self.probe.borrow_mut().queue, pos);
                kpui::Invalidation::none()
            }
            ClickStep::CaptureRevertState => {
                let counts = self.counters.snapshot();
                let mut p = self.probe.borrow_mut();
                let c = state.0.controller.borrow();
                let tab = c.active_tab().unwrap_or_else(|| panic!("active tab"));
                p.editor_text_after_revert = Some(tab.buffer().read_text().unwrap_or_default());
                p.dirty_after_revert = tab.buffer().is_dirty();
                p.hunks_after_revert = state.0.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len());
                p.popup_after_revert = state.0.shell.w6.gutter_popup_hunk;
                p.success_toast_after_revert = state.0.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == ToastSeverity::Success);
                p.editor_emits_after_click = counts.editor;
                p.overlay_emits_after_click = counts.overlay;
                kpui::Invalidation::none()
            }
            ClickStep::SendKey(vk, mods) => {
                self.probe.borrow_mut().queue.push_back(PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: vk, pressed: true, modifiers: mods });
                kpui::Invalidation::none()
            }
            ClickStep::CaptureDiskAfterSave => {
                if let Some(path) = state.0.controller.borrow().active_tab().and_then(|t| t.buffer().metadata().path().map(PathBuf::from)) {
                    self.probe.borrow_mut().disk_after_save = fs::read_to_string(path).ok();
                }
                kpui::Invalidation::none()
            }
        }
    }
}

impl Application for ProbeApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State { self.inner.initial_state() }
    fn register(&mut self, setup: &mut AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> { self.inner.register(setup) }
    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) { self.inner.emit(state, routes, scope, writer); }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> { WorkbenchApp::reducer() }

    fn on_platform_event_with_ctx(&mut self, state: &mut Self::State, event: &PlatformEvent, ctx: &EventCtx<'_>) -> kpui::Invalidation {
        if matches!(event, PlatformEvent::IdleTimeout) {
            let Some(step) = self.probe.borrow().steps.get(self.probe.borrow().step_idx).copied() else {
                return kpui::Invalidation::none();
            };
            self.probe.borrow_mut().step_idx += 1;
            return self.run_probe_step(step, state, ctx);
        }
        let inv = self.inner.on_platform_event_with_ctx(state, event, ctx);
        if matches!(event, PlatformEvent::PointerButton { button: PointerButton::Primary, pressed: true, .. }) {
            let cap = self.inner.on_pointer_capture_request(state, event, ctx);
            let mut p = self.probe.borrow_mut();
            p.kept_on_down.push(state.0.shell.w6.gutter_popup_hunk.is_some());
            p.down_capture.push(cap);
        }
        inv
    }

    fn on_pointer_capture_request(&mut self, state: &mut Self::State, event: &PlatformEvent, ctx: &EventCtx<'_>) -> CaptureRequest {
        self.inner.on_pointer_capture_request(state, event, ctx)
    }
}

fn push_click(queue: &mut VecDeque<PlatformEvent>, pos: Point<Px>) {
    queue.push_back(PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Primary, pressed: true, position: pos });
    queue.push_back(PlatformEvent::PointerButton { window: WindowId::INVALID, button: PointerButton::Primary, pressed: false, position: pos });
}

#[derive(Debug)]
struct QueueHost {
    viewport: Size<Px>,
    probe: Rc<RefCell<Probe>>,
    idle_left: usize,
}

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

fn init_git_repo(label: &str, head: &str, worktree: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w42-gutter-e2e-{label}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let git = |args: &[&str]| {
        let out = Command::new("git").current_dir(&dir).args(args).output().unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "--quiet"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "T"]);
    fs::write(dir.join("demo.rs"), head).unwrap_or_else(|e| panic!("write head: {e}"));
    git(&["add", "demo.rs"]);
    git(&["commit", "--quiet", "-m", "init"]);
    fs::write(dir.join("demo.rs"), worktree).unwrap_or_else(|e| panic!("write wt: {e}"));
    dir
}

fn setup_runtime(dir: &Path, head: &str, steps: Vec<ClickStep>) -> (AppRuntime<ProbeApp, QueueHost>, Rc<RefCell<Probe>>) {
    set_app_locale(kode_core::i18n::LocaleId::EnUs);
    let mut wb = KodeWorkbench::new(dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("demo.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let scopes_cell = Rc::new(Cell::new(None));
    let counters = Arc::new(RegionEmitCounters::default());
    let inner = WorkbenchApp::new(Rc::new(RefCell::new(wb)), &WorkbenchSettings::new().with_font_size_px(14.0))
        .with_regions(Rc::clone(&scopes_cell), Arc::clone(&counters));
    let idle_left = steps.len() + 2;
    let probe = Rc::new(RefCell::new(Probe { steps, ..Probe::default() }));
    let mut rt = AppRuntime::new(
        ProbeApp { inner, probe: Rc::clone(&probe), counters },
        QueueHost { viewport: Size::new(Px(1280.0), Px(820.0)), probe: Rc::clone(&probe), idle_left },
    ).unwrap_or_else(|e| panic!("rt: {e}"));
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
    scopes_cell.set(Some(RegionScopes { root, topbar, left, editor, bottom, right, status, overlay }));
    let file_id = {
        let st = rt.state().unwrap_or_else(|e| panic!("st: {e}"));
        gutter_diff::enqueue_head_blob_for_test(&st.0, "demo.rs", head);
        st.0.paths.borrow_mut().intern("demo.rs")
    };
    rt.dispatch_message(WorkbenchMsg::OpenFile(file_id)).unwrap_or_else(|e| panic!("open: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("initial frame: {e}"));
    (rt, probe)
}

#[test]
fn real_pointer_click_revert_hunk_reverts_buffer_saves_and_undoes() {
    let dir = init_git_repo("revert", MOD_HEAD, MOD_WT);
    let (mut rt, probe) = setup_runtime(
        &dir,
        MOD_HEAD,
        vec![
            ClickStep::PollGutter,
            ClickStep::ClickGutterBar(6),
            ClickStep::HeaderChild(13),
            ClickStep::CaptureRevertState,
            ClickStep::SendKey(0x53, 2),
            ClickStep::CaptureDiskAfterSave,
            ClickStep::SendKey(0x5A, 2),
        ],
    );
    let _ = rt.run_until_close();
    let p = probe.borrow();
    assert_eq!(p.popup_after_gutter_click, Some(0), "clicking Git gutter bar must open popover");
    assert_eq!(p.selection_after_gutter_click, None, "clicking Git gutter bar must not select line text");
    assert_eq!(p.kept_on_down, vec![false, true], "hits={:?}", p.hit_keys);
    assert_eq!(p.down_capture, vec![CaptureRequest::Keep, CaptureRequest::Keep]);
    assert_eq!(p.editor_text_after_revert.as_deref(), Some(MOD_HEAD));
    assert_eq!(p.popup_after_revert, None);
    assert_eq!(p.hunks_after_revert, Some(0));
    assert!(p.dirty_after_revert);
    assert!(p.editor_emits_after_click > p.editor_emits_before_click);
    assert!(p.overlay_emits_after_click > p.overlay_emits_before_click);
    assert!(p.success_toast_after_revert);
    assert_eq!(p.disk_after_save.as_deref(), Some(MOD_HEAD));
    drop(p);
    let text_after_undo = rt.state().unwrap_or_else(|e| panic!("st: {e}")).0.controller.borrow()
        .active_tab().and_then(|t| t.buffer().read_text().ok()).unwrap_or_default();
    assert_eq!(text_after_undo, MOD_WT);
    drop(rt);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scrim_has_region_role_and_does_not_masquerade_as_revert_button() {
    use kpui::prelude::SemanticRole;
    let dir = init_git_repo("scrim-a11y", MOD_HEAD, MOD_WT);
    let (mut rt, _probe) = setup_runtime(&dir, MOD_HEAD, vec![ClickStep::OpenFirstHunk]);
    let _ = rt.run_until_close();
    let editor_scope = rt.region_scope(REGION_EDITOR).unwrap_or_else(|| panic!("missing editor scope"));
    let kernel = rt.kernel();
    let mut scrim_a11y = None;
    let mut revert_buttons = 0usize;
    let slots = kernel.committed_scope_slots(editor_scope).unwrap_or(&[]);
    for (idx, slot) in slots.iter().enumerate() {
        let Some((role, name)) = kernel.committed_a11y(editor_scope, idx as u32) else { continue; };
        if slot.key == GUTTER_DIFF_POPUP_SCRIM_KEY {
            scrim_a11y = Some((role, name.to_owned()));
        }
        if role == SemanticRole::Button && name.contains("Revert Hunk") {
            revert_buttons += 1;
        }
    }
    assert_eq!(scrim_a11y.map(|(r, _)| r), Some(SemanticRole::Region), "scrim must expose Region role, never phantom Button");
    assert_eq!(revert_buttons, 1, "exactly one Button may match 'Revert Hunk'");
    drop(rt);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn real_pointer_clicks_exercise_copy_stage_show_diff_prev_next_and_scrim() {
    let dir_copy = init_git_repo("copy-diff", MOD_HEAD, MOD_WT);
    let (mut rt_copy, p_copy) = setup_runtime(&dir_copy, MOD_HEAD, vec![ClickStep::OpenFirstHunk, ClickStep::HeaderChild(14), ClickStep::HeaderChild(15)]);
    let _ = rt_copy.run_until_close();
    assert_eq!(p_copy.borrow().kept_on_down, vec![true, true]);
    {
        let st = rt_copy.state().unwrap_or_else(|e| panic!("st: {e}"));
        assert!(st.0.pending_commands.iter().any(|cmd| matches!(
            cmd, PlatformCommand::SetClipboardText { text } if text == "        self.amount > 0"
        )));
        assert!(st.0.controller.borrow().git_log().diff_projection().is_some());
        assert_eq!(st.0.shell.w6.gutter_popup_hunk, None);
    }
    drop(rt_copy);
    let _ = fs::remove_dir_all(&dir_copy);

    let dir_stage = init_git_repo("stage", MOD_HEAD, MOD_WT);
    let (mut rt_stage, p_stage) = setup_runtime(&dir_stage, MOD_HEAD, vec![ClickStep::OpenFirstHunk, ClickStep::HeaderChild(12)]);
    let _ = rt_stage.run_until_close();
    assert_eq!(p_stage.borrow().kept_on_down, vec![true]);
    {
        let st = rt_stage.state().unwrap_or_else(|e| panic!("st: {e}"));
        assert_eq!(st.0.shell.w6.gutter_popup_hunk, None);
        assert!(st.0.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == ToastSeverity::Success), "Stage Hunk must emit success toast");
    }
    let cached = Command::new("git").current_dir(&dir_stage).args(["diff", "--cached"]).output().unwrap_or_else(|e| panic!("git: {e}"));
    assert!(String::from_utf8_lossy(&cached.stdout).contains("self.amount >= 42"));
    drop(rt_stage);
    let _ = fs::remove_dir_all(&dir_stage);

    let mid: String = (2..=11).map(|i| format!("line{i}\n")).collect();
    let multi_head = format!("line1\n{mid}line12\n");
    let multi_wt = format!("LINE1\n{mid}LINE12\n");
    let dir_nav = init_git_repo("nav", &multi_head, &multi_wt);
    let (mut rt_nav, p_nav) = setup_runtime(
        &dir_nav,
        &multi_head,
        vec![
            ClickStep::OpenFirstHunk,
            ClickStep::HeaderChild(11),
            ClickStep::RecordHunk,
            ClickStep::HeaderChild(10),
            ClickStep::RecordHunk,
            ClickStep::ScrimOutside,
        ],
    );
    let _ = rt_nav.run_until_close();
    assert_eq!(p_nav.borrow().observed_hunks, vec![Some(1), Some(0)]);
    assert_eq!(rt_nav.state().unwrap_or_else(|e| panic!("st: {e}")).0.shell.w6.gutter_popup_hunk, None);
    drop(rt_nav);
    let _ = fs::remove_dir_all(&dir_nav);
}
