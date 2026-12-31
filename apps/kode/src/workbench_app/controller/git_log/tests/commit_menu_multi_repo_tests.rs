// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-repository integration tests for the Git Log commit row right-click context menu.
//!
//! Creates a parent workspace containing two sibling Git repositories (`repo_a` and `repo_b`)
//! and verifies all six core commit menu actions target `repo_b` exclusively when invoked on
//! a commit belonging to `repo_b`, leaving `repo_a` untouched.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use kode_core::WorkbenchSettings;
use kode_git::DiffCompareMode;
use kpui::platform::PlatformCommand;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use crate::fixture::create_workbench_runtime;
use crate::workbench_app::controller::git_commit::branch_ops::flow::reduce_confirm_new_branch;
use crate::workbench_app::emit::bottom::git_log::log_models::{CommitMenuAction, ResetMode};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::git_log_lsp::W9Msg;
use crate::workbench_app::services::notifications::ToastSeverity;

struct MultiRepoWorkspace {
    root: PathBuf,
    repo_a: PathBuf,
    repo_b: PathBuf,
}

impl MultiRepoWorkspace {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("kode-w46-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo_a = root.join("repo_a");
        let repo_b = root.join("repo_b");
        std::fs::create_dir_all(&repo_a).unwrap_or_else(|e| panic!("mkdir repo_a: {e}"));
        std::fs::create_dir_all(&repo_b).unwrap_or_else(|e| panic!("mkdir repo_b: {e}"));
        let ws = Self { root, repo_a, repo_b };
        for dir in [&ws.repo_a, &ws.repo_b] {
            ws.git_in(dir, &["init", "-b", "main"]);
            ws.git_in(dir, &["config", "user.name", "W46 Test"]);
            ws.git_in(dir, &["config", "user.email", "w46@example.com"]);
            ws.git_in(dir, &["config", "core.autocrlf", "false"]);
        }
        ws
    }

    fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} in {} failed: {}",
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn write(&self, dir: &Path, rel: &str, body: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        std::fs::write(path, body).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn commit(&self, dir: &Path, msg: &str) -> String {
        self.git_in(dir, &["add", "."]);
        self.git_in(dir, &["commit", "--quiet", "-m", msg]);
        self.git_in(dir, &["rev-parse", "HEAD"])
    }
}

impl Drop for MultiRepoWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn find_handle_by_oid(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    oid: &str,
) -> kode_git::CommitHandle {
    let wb = session.controller.borrow();
    wb.git_log()
        .git_log_projection()
        .commits
        .iter()
        .find(|c| c.oid.as_str() == oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("commit {oid} not found in git log"))
}

fn drain_git_and_toasts(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
) -> Vec<(ToastSeverity, String)> {
    let mut wb = session.controller.borrow_mut();
    let _ = wb.git_log_mut().drain_async_git_until_idle(Duration::from_secs(5));
    wb.git_log_mut().take_async_toasts()
}

fn verify_copy_and_new_branch(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    ws: &MultiRepoWorkspace,
    b_base_h: kode_git::CommitHandle,
    b_base: &str,
) -> u64 {
    let hash_closed = session.controller.borrow().git_log().overlay_impact_hash();
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_base_h.raw())))
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    let hash_menu_open = session.controller.borrow().git_log().overlay_impact_hash();
    assert_ne!(hash_closed, hash_menu_open, "overlay hash must change when commit menu opens");

    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::CopyRevision.raw())))
        .unwrap_or_else(|e| panic!("copy rev: {e}"));
    let state_after_copy = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.clone();
    assert!(
        state_after_copy
            .pending_commands
            .iter()
            .any(|cmd| matches!(cmd, PlatformCommand::SetClipboardText { text } if text.as_str() == b_base)),
        "expected clipboard copy of full repo_b OID {b_base}"
    );
    let (toasts, _) = state_after_copy.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| t.severity == ToastSeverity::Success), "Copy Revision Number must emit Success toast");

    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_base_h.raw())))
        .unwrap_or_else(|e| panic!("open menu 2: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::NewBranch.raw())))
        .unwrap_or_else(|e| panic!("new branch action: {e}"));
    let mut branch_state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.clone();
    let expected_repo_b = std::fs::canonicalize(&ws.repo_b).unwrap_or_else(|_| ws.repo_b.clone());
    let actual_repo_b = branch_state.shell.w6.pending_branch_base_repo.as_deref().and_then(|p| std::fs::canonicalize(p).ok());
    assert_eq!(actual_repo_b.as_deref(), Some(expected_repo_b.as_path()), "pending_branch_base_repo must anchor to repo_b");
    branch_state.shell.new_branch_name = "from-b-base".to_owned();
    branch_state.shell.new_branch_checkout = false;
    reduce_confirm_new_branch(&mut branch_state).unwrap_or_else(|e| panic!("confirm branch: {e}"));
    let _ = drain_git_and_toasts(session);
    assert_eq!(ws.git_in(&ws.repo_b, &["rev-parse", "refs/heads/from-b-base"]), b_base);
    assert!(ws.git_in(&ws.repo_a, &["branch", "--list", "from-b-base"]).is_empty());
    hash_menu_open
}

fn verify_compare_and_cherry_pick(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    ws: &MultiRepoWorkspace,
    b_base_h: kode_git::CommitHandle,
    b_pick_h: kode_git::CommitHandle,
    b_base: &str,
) {
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_base_h.raw())))
        .unwrap_or_else(|e| panic!("open menu 3: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::CompareWithLocal.raw())))
        .unwrap_or_else(|e| panic!("compare local: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        let target = wb.git_log().active_diff_target();
        assert!(
            matches!(target, Some((_, DiffCompareMode::RefVsWorktree { ref git_ref })) if git_ref == b_base),
            "Compare with Local must open RefVsWorktree for {b_base}, got {target:?}"
        );
        let first = target.map(|(p, _)| p).unwrap_or_default();
        wb.git_log_mut().step_file(1).unwrap_or_else(|e| panic!("step_file in repo_b: {e}"));
        let second = wb.git_log().active_diff_target().map(|(p, _)| p).unwrap_or_default();
        assert_ne!(first, second, "multi-file commit in repo_b must step to second file inside repo_b");
    }

    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_pick_h.raw())))
        .unwrap_or_else(|e| panic!("open menu 4: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::CherryPick.raw())))
        .unwrap_or_else(|e| panic!("cherry-pick: {e}"));
    let pick_toasts = drain_git_and_toasts(session);
    assert!(pick_toasts.iter().any(|(sev, _)| *sev == ToastSeverity::Success), "Cherry-Pick must emit Success toast, got {pick_toasts:?}");
    assert!(ws.repo_b.join("pick.txt").exists(), "cherry-pick must apply in repo_b");
    assert!(!ws.repo_a.join("pick.txt").exists(), "repo_a must remain untouched");
}

fn verify_reset_checkout_and_console(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    ws: &MultiRepoWorkspace,
    hash_menu_open: u64,
    b_base: &str,
    b_feat: &str,
    a_head: &str,
) {
    let b_feat_h = find_handle_by_oid(session, b_feat);
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_feat_h.raw())))
        .unwrap_or_else(|e| panic!("open menu 5: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::ResetBranch.raw())))
        .unwrap_or_else(|e| panic!("open reset modal: {e}"));
    let hash_reset_mixed = session.controller.borrow().git_log().overlay_impact_hash();
    assert_ne!(hash_menu_open, hash_reset_mixed, "overlay hash must change when Reset modal opens");
    session.controller.borrow_mut().git_log_mut().select_reset_mode(ResetMode::Soft);
    let hash_reset_soft = session.controller.borrow().git_log().overlay_impact_hash();
    assert_ne!(hash_reset_mixed, hash_reset_soft, "overlay hash must change when Reset mode switches");
    session.controller.borrow_mut().git_log_mut().confirm_reset_modal().unwrap_or_else(|e| panic!("confirm soft reset: {e}"));
    let reset_toasts = drain_git_and_toasts(session);
    assert!(reset_toasts.iter().any(|(sev, _)| *sev == ToastSeverity::Success), "Reset --soft must emit Success toast, got {reset_toasts:?}");
    assert_eq!(ws.git_in(&ws.repo_b, &["rev-parse", "HEAD"]), b_feat);
    assert!(session.controller.borrow_mut().git_log_mut().take_pending_buffer_reload(), "Reset must request open buffer reload");

    ws.git_in(&ws.repo_b, &["reset", "--hard", "HEAD"]);
    {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().refresh_async();
        let _ = wb.git_log_mut().drain_async_git_until_idle(Duration::from_secs(5));
    }

    let b_base_h2 = find_handle_by_oid(session, b_base);
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_base_h2.raw())))
        .unwrap_or_else(|e| panic!("open menu 6: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::CheckoutRevision.raw())))
        .unwrap_or_else(|e| panic!("checkout rev: {e}"));
    let co_toasts = drain_git_and_toasts(session);
    assert!(co_toasts.iter().any(|(sev, _)| *sev == ToastSeverity::Success), "Checkout Revision must emit Success toast, got {co_toasts:?}");
    assert_eq!(ws.git_in(&ws.repo_b, &["rev-parse", "HEAD"]), b_base);
    assert!(session.controller.borrow_mut().git_log_mut().take_pending_buffer_reload(), "Checkout Revision must request open buffer reload");
    assert_eq!(ws.git_in(&ws.repo_a, &["rev-parse", "HEAD"]), a_head, "repo_a HEAD must remain untouched");

    let console_entries = session.controller.borrow().git_log().git_log_projection().console_entries;
    for needle in ["cherry-pick", "reset --soft", "switch --detach"] {
        assert!(console_entries.iter().any(|e| e.command_label.contains(needle)), "expected Git Console entry containing {needle:?}, got {console_entries:?}");
    }
    assert!(
        console_entries.iter().filter(|e| e.command_label.contains("cherry-pick")).all(|e| e.repo_name == "repo_b"),
        "repo_b operations must be attributed to repo_b in Git Console, got {console_entries:?}"
    );
}

#[test]
fn multi_repo_commit_menu_targets_repo_b_exclusively_for_all_six_actions() {
    let ws = MultiRepoWorkspace::new("multi-target");
    ws.write(&ws.repo_a, "a.txt", "alpha v1\n");
    let a_head = ws.commit(&ws.repo_a, "repo_a initial");
    ws.write(&ws.repo_b, "b1.txt", "beta 1\n");
    ws.write(&ws.repo_b, "b2.txt", "beta 2\n");
    let b_base = ws.commit(&ws.repo_b, "repo_b base");
    ws.write(&ws.repo_b, "b1.txt", "beta 1 updated\n");
    ws.write(&ws.repo_b, "b2.txt", "beta 2 updated\n");
    let b_feat = ws.commit(&ws.repo_b, "repo_b feat");
    ws.git_in(&ws.repo_b, &["checkout", "-q", "-b", "side-b", &b_base]);
    ws.write(&ws.repo_b, "pick.txt", "picked from side-b\n");
    let b_pick = ws.commit(&ws.repo_b, "repo_b pickable");
    ws.git_in(&ws.repo_b, &["checkout", "-q", "main"]);

    let mut session = create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &ws.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("session init: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().refresh_async();
        let _ = wb.git_log_mut().drain_async_git_until_idle(Duration::from_secs(5));
        wb.git_log_mut().clear_console();
    }

    let b_base_h = find_handle_by_oid(&session, &b_base);
    let b_pick_h = find_handle_by_oid(&session, &b_pick);
    let hash_menu_open = verify_copy_and_new_branch(&mut session, &ws, b_base_h, &b_base);
    verify_compare_and_cherry_pick(&mut session, &ws, b_base_h, b_pick_h, &b_base);
    verify_reset_checkout_and_console(&mut session, &ws, hash_menu_open, &b_base, &b_feat, &a_head);
}
