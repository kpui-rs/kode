// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 56 regression tests covering:
//! 1. Quick-action strip icon-to-text gap, balanced full-width layout, and deduplicated actions.
//! 2. Branch Popup card `SemanticRole::Menu` and scrim `SemanticRole::Region`.
//! 3. Active-editor sub-repo sync when opening the Branch Popup in multi-repo workspaces.
//! 4. Progress-toast auto-replacement so completion toasts never stack over background notices.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_git::discover_workspace_repos;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Px, SemanticRole, Size, SlotWriter,
    ValueState, WindowId,
};
use kpui::types::ScopeId;

use super::super::branch_actions::BRANCH_LIST_WIDTH_PX;
use super::quick_strip::{STRIP_ICON_TEXT_GAP_PX, compute_strip_button_widths};
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::menu_bar::toggle_popup;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::services::notifications::{GIT_BG_PROGRESS_KEY, ToastSeverity};
use crate::workbench_app::shell_state::PopupKind;

static W56_SEQ: AtomicU64 = AtomicU64::new(1);

struct W56TempWorkspace {
    root: PathBuf,
}

impl W56TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = W56_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w56-branch-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self { root }
    }

    fn init_repo(&self, rel: &str, file: &str) -> PathBuf {
        let dir = self.root.join(rel);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir repo: {e}"));
        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.name", "Alice"]);
        run_git(&dir, &["config", "user.email", "alice@example.com"]);
        fs::write(dir.join(file), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&dir, &["add", "-A"]);
        run_git(&dir, &["commit", "-m", "init"]);
        dir
    }
}

impl Drop for W56TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

struct SeededBranchPopupApp(WorkbenchApp);

impl Application for SeededBranchPopupApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut s = <WorkbenchApp as Application>::initial_state(&self.0);
        s.0.shell.open_popup = Some(PopupKind::Branch);
        s.0.shell.w6.git_multi.active_index = Some(0);
        s.0.shell.w6.git_multi.repos = vec![GitRepoUiEntry {
            index: 0,
            name: "repo-a".to_owned(),
            branch: "main".to_owned(),
            is_active: true,
            ..GitRepoUiEntry::default()
        }];
        s
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.0, setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        <WorkbenchApp as Application>::emit(&self.0, state, routes, scope, writer);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

#[test]
fn strip_widths_fill_inner_width_and_icon_gap_is_crisp() {
    assert!((4.0..=6.0).contains(&STRIP_ICON_TEXT_GAP_PX));
    let labels = ["New Branch…", "Fetch", "Pull", "Push"];
    let widths = compute_strip_button_widths(labels, BRANCH_LIST_WIDTH_PX, 4.0);
    let total: f32 = widths.iter().sum::<f32>() + 12.0;
    assert!(
        (total - BRANCH_LIST_WIDTH_PX).abs() < 0.01,
        "strip widths {widths:?} + gaps must equal {BRANCH_LIST_WIDTH_PX}px, got {total}px"
    );
}

#[test]
fn branch_popup_exposes_menu_role_spacer_and_no_duplicate_actions() {
    let tmp = W56TempWorkspace::new("popup-a11y");
    let repo = tmp.init_repo("repo-a", "a.rs");
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        KodeWorkbench::new(&repo).unwrap_or_else(|e| panic!("open wb: {e}")),
    ));
    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(std::rc::Rc::clone(&controller), &WorkbenchSettings::new())
        .with_regions(
            std::rc::Rc::clone(&scopes_cell),
            std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
        );
    let mut rt = AppRuntime::new(
        SeededBranchPopupApp(inner),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
    )
    .unwrap_or_else(|e| panic!("rt: {e}"));
    let scope = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope)
        .unwrap_or_else(|e| panic!("bind: {e}"));
    let d = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: d,
        topbar: d,
        left: d,
        editor: d,
        bottom: d,
        right: d,
        status: d,
        overlay: scope,
    }));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));

    let kernel = rt.kernel();
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    let role_of = |key: NodeKey| {
        slots
            .iter()
            .position(|s| s.key == key)
            .and_then(|idx| kernel.committed_a11y(scope, idx as u32))
    };

    let scrim = NodeKey::from_str("kode/popup/scrim");
    let menu = NodeKey::from_str("kode/popup/menu");
    assert_eq!(role_of(scrim).map(|(r, _)| r), Some(SemanticRole::Region));
    assert_eq!(role_of(menu).map(|(r, _)| r), Some(SemanticRole::Menu));

    // Each quick-action pill must contain an explicit icon-to-text spacer node.
    let strip = menu.child(4);
    for idx in 0..4_u64 {
        let btn = strip.child(10 + idx);
        assert!(
            slots.iter().any(|s| s.key == btn.child(3)),
            "quick-action pill {idx} must include icon-to-text spacer"
        );
    }

    // Only one Fetch button exists (redundant header Fetch icon removed).
    let fetch_lbl = tr("git-branch-fetch");
    let fetch_buttons = (0..slots.len())
        .filter_map(|idx| kernel.committed_a11y(scope, idx as u32))
        .filter(|(role, label)| *role == SemanticRole::Button && *label == fetch_lbl)
        .count();
    assert_eq!(fetch_buttons, 1, "expected exactly 1 Fetch button");

    // New Branch and Push are NOT duplicated as menu rows below the strip.
    let menu_items: Vec<String> = (0..slots.len())
        .filter_map(|idx| kernel.committed_a11y(scope, idx as u32))
        .filter(|(role, _)| *role == SemanticRole::MenuItem)
        .map(|(_, label)| label.to_owned())
        .collect();
    assert!(!menu_items.iter().any(|l| l == &tr("git-branch-action-new")));
    assert!(!menu_items.iter().any(|l| l == &tr("git-branch-action-push")));
}

#[test]
fn opening_branch_popup_syncs_active_sub_repo_to_active_editor_tab() {
    let tmp = W56TempWorkspace::new("editor-repo-sync");
    let _repo_a = tmp.init_repo("repo-a", "a.rs");
    let repo_b = tmp.init_repo("repo-b", "b.rs");
    let discovered = discover_workspace_repos(&tmp.root, 2);
    let idx_a = discovered
        .iter()
        .position(|r| r.name == "repo-a")
        .unwrap_or_else(|| panic!("missing repo-a"));
    let idx_b = discovered
        .iter()
        .position(|r| r.name == "repo-b")
        .unwrap_or_else(|| panic!("missing repo-b"));

    let mut wb = KodeWorkbench::new(&tmp.root).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.set_multi_repo_active_keeping_stale_repo_for_test(discovered, Some(idx_a));
    wb.open_file("repo-b/b.rs")
        .unwrap_or_else(|e| panic!("open b.rs: {e}"));

    let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    toggle_popup(&mut state, PopupKind::Branch)
        .unwrap_or_else(|e| panic!("open branch popup: {e}"));

    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
    assert_eq!(
        canonical(&state.controller.borrow().active_branch_repo_root()),
        canonical(&repo_b)
    );
    assert_eq!(state.shell.w6.git_multi.active_index, Some(idx_b));

    // Explicit user selection inside the open popup switches back to repo-a cleanly.
    let switched = state.controller.borrow_mut().switch_active_git_repo(idx_a);
    assert!(switched);
    assert_eq!(
        canonical(&state.controller.borrow().active_branch_repo_root()),
        canonical(&_repo_a)
    );
}

#[test]
fn opening_branch_popup_on_sub_repo_immediately_populates_sub_repo_branches() {
    let tmp = W56TempWorkspace::new("editor-repo-branches-immediate");
    let repo_a = tmp.init_repo("repo-a", "a.rs");
    run_git(&repo_a, &["checkout", "-q", "-b", "feat-a"]);
    let repo_b = tmp.init_repo("repo-b", "b.rs");
    run_git(&repo_b, &["checkout", "-q", "-b", "feat-b"]);
    let discovered = discover_workspace_repos(&tmp.root, 2);
    let idx_a = discovered
        .iter()
        .position(|r| r.name == "repo-a")
        .unwrap_or_else(|| panic!("missing repo-a"));
    let idx_b = discovered
        .iter()
        .position(|r| r.name == "repo-b")
        .unwrap_or_else(|| panic!("missing repo-b"));

    let mut wb = KodeWorkbench::new(&tmp.root).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.set_multi_repo_active_keeping_stale_repo_for_test(discovered, Some(idx_a));
    wb.open_file("repo-b/b.rs")
        .unwrap_or_else(|e| panic!("open b.rs: {e}"));

    let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    toggle_popup(&mut state, PopupKind::Branch)
        .unwrap_or_else(|e| panic!("open branch popup: {e}"));

    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
    assert_eq!(state.shell.w6.git_multi.active_index, Some(idx_b));
    let ctrl = state.controller.borrow();
    let local_names: Vec<String> = ctrl
        .branch_inventory()
        .local()
        .iter()
        .map(|b| b.name().to_owned())
        .collect();
    assert!(
        local_names.iter().any(|n| n == "feat-b") && local_names.iter().any(|n| n == "main"),
        "opening Branch Popup on repo-b/b.rs must immediately list repo-b local branches without clicking Fetch; got {local_names:?}"
    );
    assert!(
        !local_names.iter().any(|n| n == "feat-a"),
        "repo-a branches must not leak into repo-b popup list; got {local_names:?}"
    );
    assert_eq!(ctrl.branch_inventory().current_branch(), Some("feat-b"));
}

#[test]
fn completion_toast_replaces_in_progress_background_git_notice() {
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(
            KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
                .unwrap_or_else(|e| panic!("open wb: {e}")),
        )),
        WindowId::INVALID,
    );

    state
        .shell
        .notifications
        .bridge_legacy_notice(Some("Running Fetch in background…"), 1_000);
    assert_eq!(state.shell.notifications.visible_toasts().0.len(), 1);

    state.shell.notifications.push_bridged_notice_with_key(
        ToastSeverity::Success,
        "Finished git fetch",
        "git-branches",
        Some(GIT_BG_PROGRESS_KEY),
        1_500,
    );
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(
        toasts.len(),
        1,
        "completion toast must replace in-progress notice instead of stacking: {toasts:?}"
    );
    assert_eq!(toasts[0].severity, ToastSeverity::Success);
    assert_eq!(toasts[0].body, "Finished git fetch");
}
