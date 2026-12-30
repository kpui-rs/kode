// @author kongweiguang
#![deny(unsafe_code)]

//! `AppRuntime` end-to-end tests for Wave 40b `Compare with Branch…` overlay emit (Explorer and
//! Editor menus) and immediate topbar branch chip refresh after async checkout.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_git::{DiffCompareMode, DiffViewLayout};
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use super::super::context_menu::EditorContextAction;
use crate::explorer::ops::ExplorerMenuAction;
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::controller::git_commit::apply_pending_commit;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::{PopupKind, SettingsState};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w40b-rt-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self(dir);
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Tester"]);
        repo.git(&["config", "user.email", "tester@example.com"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn write(&self, rel: &str, text: &str) {
        fs::write(self.0.join(rel), text.as_bytes()).unwrap_or_else(|e| panic!("write: {e}"));
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key_press(state: &mut WorkbenchState, vk: u32) {
    let _ = handle_platform_event(
        state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: 0,
        },
    );
}

fn type_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_platform_event(
        state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: text.to_owned(),
            from_ime: false,
        },
    );
}

fn create_session(repo: &TempRepo) -> WorkbenchSession<HeadlessHost> {
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &repo.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"))
}

#[test]
fn compare_with_branch_app_runtime_explorer_and_editor_render_and_open_diff() {
    let repo = TempRepo::new("compare-e2e");
    repo.write("demo.rs", "pub fn is_paid(x: u64) -> bool {\n    x > 0\n}\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "main base"]);
    repo.git(&["checkout", "-b", "feature/demo"]);
    repo.write("demo.rs", "pub fn is_paid(x: u64) -> bool {\n    x >= 10\n}\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "feat change"]);

    let mut session = create_session(&repo);
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("initial rebuild: {e}"));
    let demo_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("demo.rs");
    assert_explorer_compare_flow(&mut session, demo_id);
    assert_editor_compare_and_diff_flow(&mut session, demo_id);
}

fn assert_explorer_compare_flow(session: &mut WorkbenchSession<HeadlessHost>, demo_id: u64) {
    let snap_before = ImpactSnapshot::capture(
        &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0,
    );
    session
        .dispatch_message(WorkbenchMsg::OpenExplorerMenu(demo_id))
        .unwrap_or_else(|e| panic!("open explorer menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ExplorerMenuAction(
            ExplorerMenuAction::CompareWithBranch as u64,
        ))
        .unwrap_or_else(|e| panic!("explorer compare with branch: {e}"));
    let snap_open = ImpactSnapshot::capture(
        &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0,
    );
    assert!(
        diff_impact_snapshots(&snap_before, &snap_open).contains(RegionMask::OVERLAY),
        "opening Compare with Branch must invalidate REGION_OVERLAY"
    );
    // Must commit with zero DuplicateLayoutOverride / KUI001 / emit failures.
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after explorer compare: {e}"));
    assert!(
        has_overlay_card(session, NodeKey::from_str("kode/compare_branch/card")),
        "picker card must commit to overlay scope from Explorer menu"
    );
    let overlay_items = collect_overlay_menu_items(session, SemanticRole::MenuItem);
    assert!(
        overlay_items.iter().any(|name| name == "main")
            && overlay_items.iter().any(|name| name == "feature/demo"),
        "Explorer picker must render both branches, got {overlay_items:?}"
    );
    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::CompareBranchDismiss.encode(),
        ))
        .unwrap_or_else(|e| panic!("dismiss picker: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after dismiss: {e}"));
    assert!(
        !has_overlay_card(session, NodeKey::from_str("kode/compare_branch/card")),
        "picker card must clear after dismiss"
    );
}

fn assert_editor_compare_and_diff_flow(
    session: &mut WorkbenchSession<HeadlessHost>,
    demo_id: u64,
) {
    session
        .dispatch_message(WorkbenchMsg::OpenFile(demo_id))
        .unwrap_or_else(|e| panic!("open demo.rs: {e}"));
    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::CompareWithBranch.encode(),
        ))
        .unwrap_or_else(|e| panic!("editor compare with branch: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after editor compare: {e}"));
    let editor_items = collect_overlay_menu_items(session, SemanticRole::MenuItem);
    assert!(
        editor_items.iter().any(|name| name == "main")
            && editor_items.iter().any(|name| name == "feature/demo"),
        "Editor picker must render both branches, got {editor_items:?}"
    );
    let main_idx = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        st.0.shell
            .w6
            .compare_branch
            .branches
            .iter()
            .position(|b| b.label == "main")
            .unwrap_or_else(|| panic!("missing main branch item"))
    };
    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::CompareBranchSelect(main_idx).encode(),
        ))
        .unwrap_or_else(|e| panic!("select main branch: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after diff open: {e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let c = st.0.controller.borrow();
    assert_eq!(c.git_log().diff_layout(), DiffViewLayout::SideBySide);
    let (_, mode) = c
        .git_log()
        .active_diff_target()
        .unwrap_or_else(|| panic!("expected active diff target"));
    assert_eq!(
        mode,
        DiffCompareMode::RefVsWorktree {
            git_ref: "refs/heads/main".to_owned(),
        }
    );
    let proj = c
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected diff projection"));
    assert!(proj.hunk_count >= 1, "expected at least 1 hunk in diff projection");
}

#[test]
fn branch_checkout_updates_topbar_branch_chip_and_invalidates_topbar_immediately() {
    let repo = TempRepo::new("topbar-chip");
    repo.write("demo.rs", "pub fn val() -> u64 { 1 }\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "main base"]);
    repo.git(&["branch", "feature/demo"]);

    // Part A: Full `apply_pending_commit` path via real Branch Popup typing `feat` + Enter.
    {
        let wb = crate::workbench_app::controller::KodeWorkbench::new(&repo.0)
            .unwrap_or_else(|e| panic!("open wb: {e}"));
        let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
        let mut state = WorkbenchState::new(controller, WindowId::INVALID);
        state.shell.open_popup = Some(PopupKind::Branch);
        type_text(&mut state, "feat");
        key_press(&mut state, 0x0D);
        assert!(state.shell.open_popup.is_none());

        let mut topbar_invalidated = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let _ = state.controller.borrow_mut().poll_async_services();
            let before = ImpactSnapshot::capture(&state);
            let _ = apply_pending_commit(&mut state);
            let after = ImpactSnapshot::capture(&state);
            if state.controller.borrow().active_branch_label() == "feature/demo" {
                topbar_invalidated = before.versions.topbar.git_gen != after.versions.topbar.git_gen
                    && diff_impact_snapshots(&before, &after).contains(RegionMask::TOPBAR);
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            topbar_invalidated,
            "apply_pending_commit must update active_branch_label, bump git_gen, and invalidate REGION_TOPBAR immediately"
        );
    }

    // Reset back to `main` and verify committed `AppRuntime` topbar slot text flips immediately.
    repo.git(&["checkout", "main"]);
    let mut session = create_session(&repo);
    let ready = Instant::now() + Duration::from_secs(10);
    while Instant::now() < ready {
        let done = {
            let mut c = session.controller.borrow_mut();
            let _ = c.poll_async_services();
            c.branch_inventory()
                .local()
                .iter()
                .any(|b| b.name() == "feature/demo")
        };
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("initial rebuild: {e}"));
    let initial_text = topbar_branch_text(&session, NodeKey::from_str("kode/topbar/branch"));
    assert_eq!(initial_text.as_deref(), Some("main"));

    let before_gen = session.controller.borrow().topbar_version().git_gen;
    session.controller.borrow_mut().note_branch_transition("feature/demo");
    let after_gen = session.controller.borrow().topbar_version().git_gen;
    assert_ne!(before_gen, after_gen, "note_branch_transition must bump topbar git_gen");
    // Trigger topbar re-emit through AppRuntime by rebuilding after state transition.
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("toggle popup: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after transition: {e}"));
    let updated_text = topbar_branch_text(&session, NodeKey::from_str("kode/topbar/branch"));
    assert_eq!(
        updated_text.as_deref(),
        Some("feature/demo"),
        "topbar branch chip must render feature/demo immediately after branch transition"
    );
}

fn has_overlay_card(session: &WorkbenchSession<HeadlessHost>, card_key: NodeKey) -> bool {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .any(|slot| slot.key == card_key)
}

fn collect_overlay_menu_items(
    session: &WorkbenchSession<HeadlessHost>,
    item_role: SemanticRole,
) -> Vec<String> {
    let overlay = session.scopes.overlay;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(overlay)
        .unwrap_or(&[]);
    (0..slots.len())
        .filter_map(|idx| match session.runtime.kernel().committed_a11y(overlay, idx as u32) {
            Some((role, name)) if role == item_role => Some(name.to_owned()),
            _ => None,
        })
        .collect()
}

fn topbar_branch_text(session: &WorkbenchSession<HeadlessHost>, branch_key: NodeKey) -> Option<String> {
    let topbar = session.scopes.topbar;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(topbar)
        .unwrap_or(&[]);
    let text_key = branch_key.child(2);
    slots
        .iter()
        .find(|slot| slot.key == text_key)
        .and_then(|slot| session.runtime.kernel().committed_text(topbar, slot))
        .map(str::to_owned)
}

fn snapshot_bounds_for_key(
    snapshot: &kpui::runtime::DerivedFrameSnapshot,
    kernel: &kpui::kernel::Kernel,
    scope: kpui::types::ScopeId,
    key: NodeKey,
    label: &str,
) -> kpui::types::Rect<kpui::types::DevicePx> {
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    let idx = slots
        .iter()
        .position(|s| s.key == key)
        .unwrap_or_else(|| panic!("missing slot for {label}"));
    let node_id = kernel
        .committed_scope_node_id(scope, idx)
        .unwrap_or_else(|| panic!("missing node id for {label}"));
    snapshot
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("missing snapped bounds for {label}"))
}

#[test]
fn compare_branch_picker_card_wraps_header_input_and_rows_with_zero_overflow() {
    let repo = TempRepo::new("card-bounds");
    repo.write("demo.rs", "pub fn val() -> u64 { 1 }\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "main base"]);
    repo.git(&["branch", "feature/demo"]);

    let viewport = Size::new(Px(1440.0), Px(900.0));
    let mut session = create_session(&repo);
    let demo_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("demo.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(demo_id))
        .unwrap_or_else(|e| panic!("open demo.rs: {e}"));
    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::CompareWithBranch.encode(),
        ))
        .unwrap_or_else(|e| panic!("open compare picker: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild: {e}"));

    let state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let scopes = session.scopes.all();
    let palette = {
        let c = state.0.controller.borrow();
        crate::workbench_app::theme::active_palette_for_state(&c, &state.0)
    };
    let input = kpui::runtime::CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        viewport,
        kpui::types::ScaleFactor::STANDARD_1X,
    );
    let mut pipeline = kpui::runtime::FramePipeline::default();
    let snapshot = pipeline
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot: {e}"));

    let kernel = session.runtime.kernel();
    let overlay = session.scopes.overlay;
    let card_key = NodeKey::from_str("kode/compare_branch/card");
    let card = snapshot_bounds_for_key(&snapshot, kernel, overlay, card_key, "card");
    let header_file =
        snapshot_bounds_for_key(&snapshot, kernel, overlay, card_key.child(1).child(4), "file");
    let filter_input =
        snapshot_bounds_for_key(&snapshot, kernel, overlay, card_key.child(2), "filter_input");

    let card_l = card.origin.x.0 as f32;
    let card_t = card.origin.y.0 as f32;
    let card_w = card.size.width.0 as f32;
    let card_r = card_l + card_w;
    let card_b = card_t + card.size.height.0 as f32;
    assert!((336.0..=360.0).contains(&card_w), "card width {card_w} must wrap picker content");
    assert!(card_w >= filter_input.size.width.0 as f32 + 8.0, "card {card_w} < input+8");
    let file_r = (header_file.origin.x.0 + header_file.size.width.0) as f32;
    assert!(file_r <= card_r - 6.0, "header file label right {file_r} overflows card {card_r}");

    let branch_count = state.0.shell.w6.compare_branch.branches.len();
    assert!(branch_count >= 2);
    for idx in 0..branch_count {
        let row_key = card_key.child(3).child(10 + idx as u64);
        let row = snapshot_bounds_for_key(&snapshot, kernel, overlay, row_key, "branch_row");
        let (rl, rt) = (row.origin.x.0 as f32, row.origin.y.0 as f32);
        let (rr, rb) = (rl + row.size.width.0 as f32, rt + row.size.height.0 as f32);
        assert!(rl >= card_l + 4.0 && rr <= card_r - 4.0, "row {idx} x=[{rl},{rr}] vs card [{card_l},{card_r}]");
        assert!(rt >= card_t + 4.0 && rb <= card_b - 4.0, "row {idx} y=[{rt},{rb}] vs card [{card_t},{card_b}]");
        for child_idx in [1_u64, 2, 4] {
            let child = snapshot_bounds_for_key(&snapshot, kernel, overlay, row_key.child(child_idx), "row_child");
            let cr = (child.origin.x.0 + child.size.width.0) as f32;
            assert!(child.origin.x.0 as f32 >= card_l && cr <= card_r, "row {idx} child {child_idx} leaked");
        }
    }
}
