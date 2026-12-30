// @author kongweiguang
#![deny(unsafe_code)]

//! Committed-frame anchoring tests: the editor context menu must open at the right-click point
//! (never the Explorer corner), and topbar Project/Branch popups must clamp inside a 420px
//! viewport at both 100% and 150% DPI.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Px, ScaleFactor, Size, SlotWriter,
    ValueState, WindowId,
};
use kpui::types::{LocalNodeKey, ScopeId};

use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::shell_state::PopupKind;

/// Minimal wrapper seeding a fixed editor right-click point before the first emitted frame.
struct EditorMenuApp {
    inner: WorkbenchApp,
    click: (f32, f32),
}

impl Application for EditorMenuApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        state.0.shell.w6.editor_context_menu = Some(self.click);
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

/// Creates a tiny disposable workspace so anchor tests never scan the whole crate tree.
fn tiny_workspace(label: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-b10-anchor-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    dir
}

/// Builds a headless runtime whose first frame already has an editor right-click menu open.
fn editor_menu_runtime(click: (f32, f32)) -> (AppRuntime<EditorMenuApp, HeadlessHost>, ScopeId) {
    editor_menu_runtime_with_size(click, Size::new(Px(1280.0), Px(820.0)))
}

/// Builds a headless runtime at an explicit viewport size with an open editor context menu.
fn editor_menu_runtime_with_size(
    click: (f32, f32),
    viewport: Size<Px>,
) -> (AppRuntime<EditorMenuApp, HeadlessHost>, ScopeId) {
    let root = tiny_workspace("editor");
    let controller = Rc::new(RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&root)
            .unwrap_or_else(|e| panic!("open workbench: {e}")),
    ));
    let scopes_cell = Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new()).with_regions(
        Rc::clone(&scopes_cell),
        std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
    );
    let app = EditorMenuApp { inner, click };
    let host = HeadlessHost::new(viewport);
    let mut runtime =
        AppRuntime::new(app, host).unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let scope = runtime
        .create_scope()
        .unwrap_or_else(|e| panic!("scope: {e}"));
    runtime
        .bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope)
        .unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom: dummy,
        right: dummy,
        status: dummy,
        overlay: scope,
    }));
    runtime
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop: {e}"));
    runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("frame: {e}"));
    (runtime, scope)
}

/// Reads the committed overlay offset of one node key, failing loudly when it is unanchored.
fn committed_offset(
    runtime: &AppRuntime<EditorMenuApp, HeadlessHost>,
    scope: ScopeId,
    key: NodeKey,
) -> (f32, f32) {
    let over = runtime
        .kernel()
        .committed_layout_override(scope, LocalNodeKey::semantic(key))
        .unwrap_or_else(|| panic!("missing layout override for {key:?}"));
    assert!(
        over.is_overlay(),
        "{key:?} must be an out-of-flow overlay card"
    );
    (over.offset_x_px(), over.offset_y_px())
}

/// Regression for the W6 bug: a right-click inside the editor anchored the menu near the
/// top-left Explorer corner instead of the pointer. The card must land exactly on the click.
#[test]
fn editor_context_menu_anchors_at_click_point_not_explorer_corner() {
    let (doc_x, doc_y) = (300.0_f32, 100.0_f32);
    let click = (doc_x + 180.0, doc_y + 202.0);
    let (runtime, scope) = editor_menu_runtime(click);
    let (x, y) = committed_offset(&runtime, scope, NodeKey::from_str("kode/editor_menu/menu"));
    assert!((x - click.0).abs() < 0.5, "expected x={}, got {x}", click.0);
    assert!((y - click.1).abs() < 0.5, "expected y={}, got {y}", click.1);
    // The legacy Explorer popup anchor lives near (220, 74); the click is far away from it.
    assert!(
        x >= 400.0 && y >= 250.0,
        "menu anchored near Explorer corner: ({x}, {y})"
    );
    // Verify distinct icons, separator before Go to Definition, local fallback enablement,
    // and disabled LSP-only Type Definition state.
    let slots = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_else(|| panic!("missing editor menu slots"));
    let menu = NodeKey::from_str("kode/editor_menu/menu");
    assert!(
        slots.iter().any(|slot| slot.key == menu.child(99)),
        "expected divider before Go to Definition"
    );
    let icons: Vec<_> = (1..=5_u64)
        .map(|idx| {
            let icon_key = menu.child(idx).child(1);
            let slot = slots
                .iter()
                .find(|s| s.key == icon_key)
                .unwrap_or_else(|| panic!("missing icon for row {idx}"));
            runtime.kernel().committed_icon_source(scope, slot)
        })
        .collect();
    let unique: std::collections::HashSet<_> = icons.iter().flatten().collect();
    assert_eq!(unique.len(), 5, "all 5 editor menu icons must be distinct");
    let goto_slot = slots
        .iter()
        .find(|s| s.key == menu.child(5))
        .unwrap_or_else(|| panic!("missing Go to Definition row"));
    assert_ne!(
        goto_slot.binding,
        kpui::prelude::Slot::NONE_INDEX,
        "Go to Definition must stay enabled via local symbol lookup when a document is active"
    );
    let goto_type_slot = slots
        .iter()
        .find(|s| s.key == menu.child(6))
        .unwrap_or_else(|| panic!("missing Go to Type Definition row"));
    assert_eq!(
        goto_type_slot.binding,
        kpui::prelude::Slot::NONE_INDEX,
        "Go to Type Definition must be disabled (no click binding) when LSP is not ready"
    );
}

/// Branch popup aligns flush with the live measured branch pill x-origin on wide viewports.
#[test]
fn branch_popup_aligns_with_live_branch_pill_trigger() {
    let root = tiny_workspace("kode-visual-baseline-branch-align");
    let init = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "-q", "-b", "main"])
        .output()
        .unwrap_or_else(|e| panic!("git init: {e}"));
    assert!(init.status.success(), "git init failed");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &WorkbenchSettings::new(),
        host,
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("open branch popup: {e}"));
    let over = session
        .runtime
        .kernel()
        .committed_layout_override(
            session.scopes.overlay,
            LocalNodeKey::semantic(NodeKey::from_str("kode/popup/menu")),
        )
        .unwrap_or_else(|| panic!("missing branch popup override"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("missing state: {e}"));
    let (title, branch) = {
        let controller = state.0.controller.borrow();
        let branches = controller.git_branches_arc();
        let current = branches
            .local()
            .iter()
            .find(|b| b.is_current())
            .map(|b| b.name().to_owned())
            .unwrap_or_else(|| "main".to_owned());
        (controller.workspace_title(), current)
    };
    let gap = crate::workbench_app::chrome::tokens::spacing().s4().0;
    let plan = crate::workbench_app::emit::topbar::plan_pills_for_test(
        1280.0,
        &title,
        &branch,
        "",
    );
    let expected_x = crate::workbench_app::geometry::STRIPE_W + gap + plan.project_width + gap;
    assert!(
        expected_x > 160.0,
        "test workspace name should place branch pill well past legacy 126px: {expected_x}"
    );
    assert!(
        (over.offset_x_px() - expected_x).abs() < 0.5,
        "branch popup x={} expected live trigger x={expected_x}",
        over.offset_x_px()
    );
    drop(session);
    let _ = fs::remove_dir_all(&root);
}

/// Builds a real runtime at the requested logical width and DPI, opens `popup`, and returns the
/// committed menu origin.
fn popup_offset_at(width: f32, scale: f64, popup: PopupKind) -> (f32, f32) {
    let sf = ScaleFactor::new(scale).unwrap_or_else(|e| panic!("scale: {e}"));
    let host = HeadlessHost::new(Size::new(Px(width), Px(820.0))).with_scale_factor(sf);
    let root = tiny_workspace("popup");
    let mut session = crate::fixture::create_workbench_runtime(
        &WorkbenchSettings::new(),
        host,
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(popup))
        .unwrap_or_else(|e| panic!("open popup: {e}"));
    let key = NodeKey::from_str("kode/popup/menu");
    let over = session
        .runtime
        .kernel()
        .committed_layout_override(session.scopes.overlay, LocalNodeKey::semantic(key))
        .unwrap_or_else(|| panic!("missing popup layout override"));
    assert!(
        over.is_overlay(),
        "popup menu must be anchored as an overlay card"
    );
    (over.offset_x_px(), over.offset_y_px())
}

/// Project and Branch popups clamp fully inside a 420px window at 100% and 150% DPI.
#[test]
fn project_and_branch_popups_clamp_inside_420px_at_100_and_150_dpi() {
    const CARD_MAX_W: f32 = 360.0;
    for scale in [1.0_f64, 1.5] {
        for popup in [PopupKind::Project, PopupKind::Branch] {
            let (x, y) = popup_offset_at(420.0, scale, popup);
            assert!(x >= 0.0, "scale={scale} {popup:?} x={x}");
            assert!(
                x + CARD_MAX_W <= 420.0 + 0.5,
                "scale={scale} {popup:?} clips at 420px (x={x})"
            );
            assert!(
                (y - 44.0).abs() < 0.5,
                "scale={scale} {popup:?} y={y} expected 44"
            );
        }
    }
}

/// Regression for the bottom-right clamp bug: right-clicking at (1405, 871) in a 1440x930
/// window must keep the full 9-item editor menu (285px) strictly above the 24px status bar.
#[test]
fn editor_context_menu_bottom_right_clamps_strictly_above_status_bar() {
    let vp = Size::new(Px(1440.0), Px(930.0));
    let exact_h = super::estimate_menu_height(super::editor_menu::EDITOR_BASE_ITEM_COUNT, 1);
    let margin = kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
    let max_bottom = vp.height.0 - crate::workbench_app::chrome::tokens::STATUS_HEIGHT - margin;
    for click in [(1405.0, 871.0), (1436.0, 926.0)] {
        let (runtime, scope) = editor_menu_runtime_with_size(click, vp);
        let (x, y) = committed_offset(&runtime, scope, NodeKey::from_str("kode/editor_menu/menu"));
        assert!(x >= margin, "click={click:?} left overflow: {x}");
        assert!(
            x + crate::workbench_app::chrome::tokens::MENU_MAX_W.0 <= vp.width.0 - margin + 0.01,
            "click={click:?} right overflow: x={x}"
        );
        assert!(y >= margin, "click={click:?} top overflow: {y}");
        assert!(
            y + exact_h <= max_bottom + 0.01,
            "click={click:?} status-bar overlap: y={y} + h={exact_h} > {max_bottom}"
        );
    }
}
