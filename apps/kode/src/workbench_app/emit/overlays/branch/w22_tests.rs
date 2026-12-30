// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 tests for multi-repo active targeting, 4 new submenu actions, inline Checkout Tag
//! and New Worktree forms, and real Up/Down/Enter keyboard navigation in the Branch popup.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::i18n::LocaleId;
use kode_core::WorkbenchSettings;
use kode_git::{DiscoveredRepo, GitCliRepo, discover_workspace_repos, list_worktrees};
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use super::super::branch_actions::nav::{NavTarget, QuickActionId, collect_nav_targets};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::branch_ops::ui::BranchInlineForm;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions;
use crate::workbench_app::i18n::{tr, tr_in};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{PopupKind, SettingsState};

static W22_SEQ: AtomicU64 = AtomicU64::new(1);

struct W22TempDir {
    root: PathBuf,
    extras: Vec<PathBuf>,
}

impl W22TempDir {
    fn new(label: &str) -> Self {
        let seq = W22_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w22-branch-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self {
            root,
            extras: Vec::new(),
        }
    }

    fn init_repo(&self, rel: &str) -> PathBuf {
        let dir = if rel.is_empty() {
            self.root.clone()
        } else {
            let p = self.root.join(rel);
            fs::create_dir_all(&p).unwrap_or_else(|e| panic!("mkdir repo: {e}"));
            p
        };
        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.name", "Alice"]);
        run_git(&dir, &["config", "user.email", "alice@example.com"]);
        fs::write(dir.join("base.txt"), "base\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&dir, &["add", "-A"]);
        run_git(&dir, &["commit", "-m", "init"]);
        dir
    }
}

impl Drop for W22TempDir {
    fn drop(&mut self) {
        for path in self.extras.drain(..) {
            let _ = fs::remove_dir_all(path);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn run_git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).into_owned()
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

fn make_state(root: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("open wb: {e}"));
    let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
    WorkbenchState::new(controller, WindowId::INVALID)
}

#[test]
fn multi_repo_branch_ops_target_active_sub_repo_not_workspace_root() {
    let mut tmp = W22TempDir::new("multi-target");
    let _repo_a = tmp.init_repo("repo-a");
    let repo_b = tmp.init_repo("repo-b");
    run_git(&repo_b, &["checkout", "-b", "topic-b"]);
    fs::write(repo_b.join("b.txt"), "from topic b\n").unwrap_or_else(|e| panic!("write b: {e}"));
    run_git(&repo_b, &["add", "-A"]);
    run_git(&repo_b, &["commit", "-m", "topic b"]);
    run_git(&repo_b, &["tag", "v2.0"]);
    run_git(&repo_b, &["checkout", "main"]);
    run_git(&repo_b, &["branch", "rebase-target"]);
    run_git(&repo_b, &["checkout", "rebase-target"]);
    fs::write(repo_b.join("r.txt"), "rebase\n").unwrap_or_else(|e| panic!("write r: {e}"));
    run_git(&repo_b, &["add", "-A"]);
    run_git(&repo_b, &["commit", "-m", "rebase target"]);
    run_git(&repo_b, &["checkout", "main"]);

    let discovered: Vec<DiscoveredRepo> = discover_workspace_repos(&tmp.root, 2);
    assert_eq!(discovered.len(), 2);
    let idx_b = discovered
        .iter()
        .position(|r| r.name == "repo-b")
        .unwrap_or_else(|| panic!("missing repo-b"));

    let mut state = make_state(&tmp.root);
    {
        let mut c = state.controller.borrow_mut();
        // Simulate async repo open still pending so `git.repo()` is None while `git_multi` points at repo-b.
        c.set_multi_repo_for_branch_test(discovered, Some(idx_b));
        assert_eq!(
            fs::canonicalize(c.active_branch_repo_root()).unwrap_or_else(|_| c.active_branch_repo_root()),
            fs::canonicalize(&repo_b).unwrap_or_else(|_| repo_b.clone())
        );
    }

    // Rebase targets repo-b even when workspace root has no .git directory.
    let ref_id = state
        .paths
        .borrow_mut()
        .intern("refs/heads/rebase-target");
    crate::workbench_app::messages::git_log_lsp::dispatch_branch_rebase(&mut state, ref_id)
        .unwrap_or_else(|e| panic!("rebase repo-b: {e}"));
    assert!(repo_b.join("r.txt").is_file());

    // Checkout Tag targets repo-b (with inline form).
    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_checkout_tag_form(&mut state);
    type_text(&mut state, "v2.0");
    key_press(&mut state, 0x0D);
    assert!(repo_b.join("b.txt").is_file());
    assert!(state.shell.open_popup.is_none());

    // New Worktree targets repo-b.
    let wt_path = tmp.root.join("repo-b-wt-test");
    tmp.extras.push(wt_path.clone());
    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_new_worktree_form(&mut state);
    type_text(&mut state, "feat/w22-wt");
    key_press(&mut state, 0x09); // Tab -> focus path
    if let Some(BranchInlineForm::NewWorktree {
        path, path_edited, ..
    }) = state.shell.branch_flow.inline_form.as_mut()
    {
        *path = wt_path.display().to_string();
        *path_edited = true;
    }
    key_press(&mut state, 0x0D);
    assert!(wt_path.is_dir(), "worktree directory must be created on disk");
    let cli_b = GitCliRepo::open(&repo_b).unwrap_or_else(|e| panic!("open b: {e}"));
    let wts = list_worktrees(&cli_b).unwrap_or_else(|e| panic!("list wt: {e}"));
    assert!(wts.iter().any(|w| w.short_branch() == Some("feat/w22-wt")));
}

#[test]
fn all_four_new_submenu_actions_execute_real_git_operations() {
    let mut tmp = W22TempDir::new("submenu-4");
    let repo = tmp.init_repo("app");
    let bare = tmp.root.join("remote.git");
    tmp.extras.push(bare.clone());
    run_git(&tmp.root, &["init", "--bare", bare.to_str().unwrap_or_default()]);
    run_git(&repo, &["remote", "add", "origin", bare.to_str().unwrap_or_default()]);
    run_git(&repo, &["checkout", "-b", "feature/src"]);
    fs::write(repo.join("base.txt"), "base\nfeature line\n").unwrap_or_else(|e| panic!("w: {e}"));
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "feature commit"]);
    run_git(&repo, &["checkout", "main"]);

    let mut state = make_state(&repo);

    // 1. New Branch from Here opens form seeded with selected ref.
    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_new_branch_from_here(&mut state, "refs/heads/feature/src");
    assert!(state.shell.new_branch_open);
    assert_eq!(
        state
            .shell
            .w6
            .pending_branch_base
            .as_ref()
            .map(|(a, b)| (a.as_str(), b.as_str())),
        Some(("refs/heads/feature/src", "feature/src"))
    );

    // 2. Compare with Current opens a real side-by-side DiffDocument against HEAD.
    w22_actions::compare_branch_with_current(&mut state, "refs/heads/feature/src")
        .unwrap_or_else(|e| panic!("compare: {e}"));
    assert!(state.controller.borrow().git_log().is_diff_active());
    assert!(
        state
            .shell
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("feature/src"))
    );

    // 3. Rename opens inline form and runs real `git branch -m`.
    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_rename_branch_form(&mut state, "refs/heads/feature/src");
    assert!(matches!(
        state.shell.branch_flow.inline_form,
        Some(BranchInlineForm::RenameBranch { .. })
    ));
    // Unchanged name shows inline error instead of failing silently.
    key_press(&mut state, 0x0D);
    assert!(matches!(
        state.shell.branch_flow.inline_form,
        Some(BranchInlineForm::RenameBranch { error: Some(_), .. })
    ));
    if let Some(BranchInlineForm::RenameBranch { new_name, error, .. }) =
        state.shell.branch_flow.inline_form.as_mut()
    {
        *new_name = "feature/renamed".to_owned();
        *error = None;
    }
    key_press(&mut state, 0x0D);
    assert!(state.shell.branch_flow.inline_form.is_none());
    let branches_out = run_git(&repo, &["branch", "--list"]);
    assert!(branches_out.contains("feature/renamed"));
    assert!(!branches_out.contains("feature/src"));

    // 4. Push sends branch to real bare remote on active sub-repo.
    let pushed = w22_actions::execute_branch_push(&repo, "feature/renamed")
        .unwrap_or_else(|e| panic!("push: {e}"));
    assert_eq!(pushed, "origin/feature/renamed");
    let remote_heads = run_git(&bare, &["branch", "--list"]);
    assert!(remote_heads.contains("feature/renamed"));
}

#[test]
fn submenu_emits_all_four_new_localized_actions() {
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-new-from-here"), "基于此新建分支…");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-compare-current"), "与当前分支比较");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-rename"), "重命名…");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-push-action"), "推送");

    let tmp = W22TempDir::new("submenu-emit");
    let repo = tmp.init_repo("app");
    run_git(&repo, &["branch", "topic"]);

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &repo,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("open popup: {e}"));

    let list_node = NodeKey::from_str("kode/popup/menu").child(40).child(10);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("slots"));
    let toggle_idx = slots
        .iter()
        .position(|s| s.key == list_node.child(102).child(25))
        .unwrap_or_else(|| panic!("missing submenu toggle"));
    session
        .activate_in(session.scopes.overlay, toggle_idx)
        .unwrap_or_else(|e| panic!("expand submenu: {e}"));

    let expanded = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("expanded slots"));
    let labels: Vec<String> = (0..expanded.len())
        .filter_map(|idx| {
            let (role, label) = session
                .runtime
                .kernel()
                .committed_a11y(session.scopes.overlay, idx as u32)?;
            (role == SemanticRole::MenuItem).then_some(label.to_owned())
        })
        .collect();
    for key in [
        "git-branch-new-from-here",
        "git-branch-compare-current",
        "git-branch-rename",
        "git-branch-push-action",
    ] {
        let expected = tr(key);
        assert!(
            labels.iter().any(|l| l == &expected),
            "missing submenu item '{expected}' in {labels:?}"
        );
    }
}

#[test]
fn keyboard_navigation_up_down_enter_and_layered_escape() {
    let tmp = W22TempDir::new("kb-nav");
    let repo = tmp.init_repo("app");
    run_git(&repo, &["branch", "topic"]);

    let mut state = make_state(&repo);
    state.shell.open_popup = Some(PopupKind::Branch);

    // Filter narrows quick actions to `New Worktree…` as row 0.
    type_text(&mut state, "worktree");
    let targets = {
        let c = state.controller.borrow();
        collect_nav_targets(&state.shell, c.branch_inventory(), c.active_branch_label())
    };
    assert_eq!(
        targets.first(),
        Some(&NavTarget::QuickAction(QuickActionId::NewWorktree))
    );

    // Filter auto-highlights row 0 (`New Worktree…`); Down/Up navigate and Enter opens the form.
    assert_eq!(state.shell.branch_flow.selected_row, Some(0));
    key_press(&mut state, 0x28);
    assert_eq!(state.shell.branch_flow.selected_row, Some(1));
    key_press(&mut state, 0x26);
    assert_eq!(state.shell.branch_flow.selected_row, Some(0));
    key_press(&mut state, 0x0D);
    assert!(matches!(
        state.shell.branch_flow.inline_form,
        Some(BranchInlineForm::NewWorktree { .. })
    ));

    // Esc 1 cancels inline form (keeps filter & popup open).
    key_press(&mut state, 0x1B);
    assert!(state.shell.branch_flow.inline_form.is_none());
    assert_eq!(state.shell.branch_filter, "worktree");
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));

    // Esc 2 clears search filter (keeps popup open).
    key_press(&mut state, 0x1B);
    assert!(state.shell.branch_filter.is_empty());
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));

    // Esc 3 closes the popup.
    key_press(&mut state, 0x1B);
    assert!(state.shell.open_popup.is_none());
}
