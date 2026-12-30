// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end tests verifying Topbar branch pill sync across multi-repo tab switches.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_git::{DEFAULT_REPO_SCAN_DEPTH, discover_workspace_repos};
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::super::KodeWorkbench;
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w42-topbar-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo_on_branch(dir: &Path, branch: &str, filename: &str) {
    fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir repo: {e}"));
    run_git(dir, &["init", "-b", branch]);
    run_git(dir, &["config", "user.email", "test@example.com"]);
    run_git(dir, &["config", "user.name", "Test"]);
    fs::write(dir.join(filename), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    run_git(dir, &["add", filename]);
    run_git(dir, &["commit", "-m", "initial"]);
}

fn topbar_branch_text(session: &WorkbenchSession<HeadlessHost>) -> Option<String> {
    let topbar = session.scopes.topbar;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(topbar)
        .unwrap_or(&[]);
    let text_key = NodeKey::from_str("kode/topbar/branch").child(2);
    slots
        .iter()
        .find(|slot| slot.key == text_key)
        .and_then(|slot| session.runtime.kernel().committed_text(topbar, slot))
        .map(str::to_owned)
}

fn assert_topbar_switched(
    session: &mut WorkbenchSession<HeadlessHost>,
    state: &WorkbenchState,
    before: &ImpactSnapshot,
    expected_branch: &str,
    expected_root: &Path,
) {
    let after = ImpactSnapshot::capture(state);
    assert_eq!(
        session.controller.borrow().active_branch_label(),
        expected_branch
    );
    assert_eq!(
        session.controller.borrow().active_branch_repo_root(),
        expected_root
    );
    assert_ne!(before.versions.topbar.git_gen, after.versions.topbar.git_gen);
    assert!(diff_impact_snapshots(before, &after).contains(RegionMask::TOPBAR));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild {expected_branch}: {e}"));
    assert_eq!(topbar_branch_text(session).as_deref(), Some(expected_branch));
}

#[test]
fn multi_repo_tab_activation_syncs_topbar_branch_and_invalidates_topbar() {
    let tmp = TempDir::new("sync");
    let root = &tmp.0;
    // Workspace root is NOT a git repository; it houses two independent sub-repos on distinct branches.
    init_repo_on_branch(&root.join("sub-a"), "alpha", "a.rs");
    init_repo_on_branch(&root.join("sub-b"), "beta", "b.rs");

    let repos = discover_workspace_repos(root, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    let root_of = |name: &str| {
        repos
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .dirs
            .worktree_root
            .clone()
    };
    let sub_a_root = root_of("sub-a");
    let sub_b_root = root_of("sub-b");
    let beta_idx = repos
        .iter()
        .position(|r| r.name == "sub-b")
        .unwrap_or_else(|| panic!("missing beta idx"));

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .controller
        .borrow_mut()
        .apply_discovered_repos(repos, Some(beta_idx), None, None);
    let state = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);

    // 1. Opening a file in `sub-a` switches Topbar immediately to `alpha` and clears stale warning.
    let before = ImpactSnapshot::capture(&state);
    let doc_a = session
        .controller
        .borrow_mut()
        .open_file("sub-a/a.rs")
        .unwrap_or_else(|e| panic!("open sub-a/a.rs: {e}"));
    assert_eq!(session.controller.borrow().git.last_warning(), None);
    assert_topbar_switched(&mut session, &state, &before, "alpha", &sub_a_root);

    // 2. Opening a file in `sub-b` switches Topbar immediately to `beta`.
    let before = ImpactSnapshot::capture(&state);
    let doc_b = session
        .controller
        .borrow_mut()
        .open_file("sub-b/b.rs")
        .unwrap_or_else(|e| panic!("open sub-b/b.rs: {e}"));
    assert_topbar_switched(&mut session, &state, &before, "beta", &sub_b_root);

    // 3. External branch change in `sub-a` is picked up via `.git/HEAD` on tab activation.
    run_git(&root.join("sub-a"), &["checkout", "-b", "alpha-v2"]);
    let before = ImpactSnapshot::capture(&state);
    session
        .dispatch_message(WorkbenchMsg::ActivateTab(doc_a.view_id()))
        .unwrap_or_else(|e| panic!("activate view_a: {e}"));
    assert_topbar_switched(&mut session, &state, &before, "alpha-v2", &sub_a_root);

    // 4. Switching back to `sub-b` via `activate_view` restores `beta` immediately.
    let before = ImpactSnapshot::capture(&state);
    session
        .controller
        .borrow_mut()
        .activate_view(doc_b.view_id())
        .unwrap_or_else(|e| panic!("activate view_b: {e}"));
    assert_topbar_switched(&mut session, &state, &before, "beta", &sub_b_root);

    let _ = state.controller.borrow_mut().poll_async_services();
}

#[test]
fn single_repo_follow_active_document_is_noop() {
    let tmp = TempDir::new("single_noop");
    init_repo_on_branch(&tmp.0, "main", "main.rs");
    let repos = discover_workspace_repos(&tmp.0, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 1);
    let mut wb = KodeWorkbench::new(&tmp.0).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.apply_discovered_repos(repos, Some(0), None, None);
    let _ = wb.open_file("main.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let gen_before = wb.topbar_version().git_gen;
    assert!(!wb.follow_active_document_repo());
    assert_eq!(wb.topbar_version().git_gen, gen_before);
}
