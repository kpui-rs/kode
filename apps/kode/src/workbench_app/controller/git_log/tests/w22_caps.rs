// @author kongweiguang

//! Wave 22 regression tests: multi-repo commit context menu targeting, New Tag / Reset Soft /
//! Show Diff with Local, refs search focus, favorites toggle, sort toggle, branch menu, and
//! console tab hide/show behavior.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use kode_core::WorkbenchSettings;
use kode_git::GitRefKind;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::super::async_git::CommitRepoMeta;
use super::super::branch_and_tag_ops::validate_tag_name;
use super::super::context_menu::CommitMenuExecution;
use super::TempRepo;
use crate::fixture::create_workbench_runtime;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::emit::bottom::git_log::log_models::{
    BranchMenuAction, CommitMenuAction, GitLogSortOrder,
};
use crate::workbench_app::messages::WorkbenchMsg;

fn make_multi_repo_pair(tag: &str) -> (TempRepo, TempRepo) {
    let alpha = TempRepo::new(&format!("w22-alpha-{tag}"));
    alpha.write("alpha.txt", "alpha v1\n");
    alpha.commit("alpha initial");
    alpha.write("alpha.txt", "alpha v2\n");
    alpha.commit("alpha second");

    let beta = TempRepo::new(&format!("w22-beta-{tag}"));
    beta.write("beta.txt", "beta v1\n");
    beta.commit("beta initial");
    beta.write("beta.txt", "beta v2\n");
    beta.commit("beta second");
    (alpha, beta)
}

fn tag_exists(repo_dir: &PathBuf, name: &str) -> bool {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["tag", "--list", name])
        .output()
        .unwrap_or_else(|e| panic!("git tag --list failed: {e}"));
    String::from_utf8_lossy(&out.stdout).trim() == name
}

#[test]
fn w22_validate_tag_name_rejects_invalid_and_accepts_semver() {
    assert_eq!(validate_tag_name("v1.2.3").ok().as_deref(), Some("v1.2.3"));
    assert_eq!(
        validate_tag_name("  release/2026.1  ").ok().as_deref(),
        Some("release/2026.1")
    );
    assert!(validate_tag_name("").is_err());
    assert!(validate_tag_name("bad tag").is_err());
    assert!(validate_tag_name("a..b").is_err());
    assert!(validate_tag_name("foo.lock").is_err());
    assert!(validate_tag_name("-bad").is_err());
}

fn install_beta_oldest(
    ctrl: &mut GitLogController,
    beta: &TempRepo,
    beta_first_oid: &str,
) -> kode_git::CommitHandle {
    let beta_dirs =
        kode_git::resolve_git_dirs_in_ancestors(&beta.dir).unwrap_or_else(|e| panic!("{e}"));
    let beta_log = kode_git::load_merged_log(
        &[kode_git::DiscoveredRepo {
            name: "repo-beta".to_owned(),
            relative_path: "repo-beta".to_owned(),
            dirs: beta_dirs,
            branch_hint: Some("main".to_owned()),
        }],
        &kode_git::GitLogFilter::default(),
        10,
        10,
    );
    let mut paginator = kode_git::GraphPaginator::new(kode_git::GitLogFilter::default(), 20);
    for entry in beta_log {
        let _ = paginator.push_raw_page(vec![entry.record], false);
    }
    let handle = paginator
        .commits()
        .iter()
        .find(|c| c.oid.as_str() == beta_first_oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("expected beta oldest commit handle"));
    ctrl.set_paginator_for_test(paginator);
    ctrl.e4.commit_repos.insert(
        handle,
        CommitRepoMeta {
            name: "repo-beta".to_owned(),
            root: beta.dir.clone(),
        },
    );
    handle
}

#[test]
fn w22_new_tag_and_diff_local_target_secondary_sub_repo() {
    let (alpha, beta) = make_multi_repo_pair("tag-diff");
    let beta_first_oid = beta.git(&["rev-list", "--max-parents=0", "HEAD"]).trim().to_owned();
    let mut controller = GitLogController::new(alpha.dir.clone());
    let beta_oldest = install_beta_oldest(&mut controller, &beta, &beta_first_oid);

    controller.open_commit_menu(beta_oldest).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(controller.commit_menu().map(|m| m.repo_root.clone()), Some(beta.dir.clone()));
    controller.execute_commit_menu_action(CommitMenuAction::NewTag).unwrap_or_else(|e| panic!("{e}"));
    assert!(controller.tag_prompt().is_some());
    controller.tag_prompt_push_text("v0.9.0");
    controller.confirm_tag_prompt().unwrap_or_else(|e| panic!("{e}"));
    let _ = controller.drain_async_git_until_idle(Duration::from_secs(5));
    assert!(tag_exists(&beta.dir, "v0.9.0"), "tag missing on repo-beta");
    assert!(!tag_exists(&alpha.dir, "v0.9.0"), "tag leaked to repo-alpha");

    let beta_oldest = install_beta_oldest(&mut controller, &beta, &beta_first_oid);
    beta.write("beta.txt", "beta local edit\n");
    controller.open_commit_menu(beta_oldest).unwrap_or_else(|e| panic!("{e}"));
    controller.execute_commit_menu_action(CommitMenuAction::CompareWithLocal).unwrap_or_else(|e| panic!("{e}"));
    assert!(controller.is_diff_active());
    let diff = controller.diff_projection().unwrap_or_else(|| panic!("expected active diff view"));
    assert_eq!(diff.path, "beta.txt");
    assert!(!diff.right_header.is_empty());
}

#[test]
fn w22_reset_soft_and_hard_target_secondary_sub_repo_never_primary() {
    let (alpha, beta) = make_multi_repo_pair("resets");
    let beta_first_oid = beta.git(&["rev-list", "--max-parents=0", "HEAD"]).trim().to_owned();
    let alpha_head_before = alpha.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let mut controller = GitLogController::new(alpha.dir.clone());

    let beta_oldest = install_beta_oldest(&mut controller, &beta, &beta_first_oid);
    controller.open_commit_menu(beta_oldest).unwrap_or_else(|e| panic!("{e}"));
    controller.execute_commit_menu_action(CommitMenuAction::ResetBranch).unwrap_or_else(|e| panic!("{e}"));
    controller.select_reset_mode(
        crate::workbench_app::emit::bottom::git_log::log_models::ResetMode::Soft,
    );
    let soft_out = controller.confirm_reset_modal().unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(soft_out, CommitMenuExecution::Completed { .. }));
    let _ = controller.drain_async_git_until_idle(Duration::from_secs(5));
    assert_eq!(beta.git(&["rev-parse", "HEAD"]).trim(), beta_first_oid);
    assert_eq!(alpha.git(&["rev-parse", "HEAD"]).trim(), alpha_head_before);

    let beta_oldest = install_beta_oldest(&mut controller, &beta, &beta_first_oid);
    controller.open_commit_menu(beta_oldest).unwrap_or_else(|e| panic!("{e}"));
    controller.execute_commit_menu_action(CommitMenuAction::ResetBranch).unwrap_or_else(|e| panic!("{e}"));
    {
        let modal = controller
            .reset_modal()
            .unwrap_or_else(|| panic!("expected open reset modal"));
        let expected = std::fs::canonicalize(&beta.dir).unwrap_or_else(|_| beta.dir.clone());
        let actual = std::fs::canonicalize(&modal.repo_root).unwrap_or_else(|_| modal.repo_root.clone());
        assert_eq!(actual, expected);
    }
    controller.select_reset_mode(
        crate::workbench_app::emit::bottom::git_log::log_models::ResetMode::Hard,
    );
    controller.confirm_reset_modal().unwrap_or_else(|e| panic!("{e}"));
    let _ = controller.drain_async_git_until_idle(Duration::from_secs(5));
    assert_eq!(alpha.git(&["rev-parse", "HEAD"]).trim(), alpha_head_before);
    assert!(alpha.git(&["for-each-ref", "refs/kode-backup/"]).trim().is_empty());
    assert!(!beta.git(&["for-each-ref", "refs/kode-backup/"]).trim().is_empty());
}

#[test]
fn w22_sort_toggle_and_favorites_toggle_do_not_collapse_head() {
    let repo = TempRepo::new("w22-sort-favs");
    repo.write("f.txt", "1\n");
    repo.commit("first");
    repo.write("f.txt", "2\n");
    repo.commit("second");
    repo.write("f.txt", "3\n");
    repo.commit("third");

    let mut controller = GitLogController::new(repo.dir.clone());
    assert_eq!(controller.sort_order(), GitLogSortOrder::NewestFirst);
    let newest_first: Vec<String> = controller
        .git_log_projection()
        .commits
        .into_iter()
        .map(|c| c.subject)
        .collect();
    assert_eq!(newest_first.first().map(String::as_str), Some("third"));

    controller.select_ref_index_async(GitLogController::ref_toggle_sort_order_payload() as usize);
    assert_eq!(controller.sort_order(), GitLogSortOrder::OldestFirst);
    let oldest_first: Vec<String> = controller
        .git_log_projection()
        .commits
        .into_iter()
        .map(|c| c.subject)
        .collect();
    assert_eq!(oldest_first.first().map(String::as_str), Some("first"));

    let collapsed_before = controller.collapsed_ref_groups();
    controller
        .select_ref_index_async(GitLogController::ref_toggle_favorites_only_payload() as usize);
    assert!(controller.favorites_only());
    assert_eq!(
        controller.collapsed_ref_groups(),
        collapsed_before,
        "favorites toggle must NOT collapse HEAD header"
    );
}

#[test]
fn w22_branch_menu_and_delete_guard_protect_current_head() {
    let repo = TempRepo::new("w22-branch-menu");
    repo.write("f.txt", "1\n");
    repo.commit("init");
    repo.git(&["branch", "feature/demo"]);

    let mut controller = GitLogController::new(repo.dir.clone());
    let proj = controller.git_log_projection();
    let main_idx = proj
        .refs
        .iter()
        .position(|r| r.kind == GitRefKind::Local && r.is_current)
        .unwrap_or_else(|| panic!("missing current branch ref"));
    let feature_idx = proj
        .refs
        .iter()
        .position(|r| r.kind == GitRefKind::Local && r.name == "feature/demo")
        .unwrap_or_else(|| panic!("missing feature/demo ref"));

    // Deleting current HEAD is strictly rejected.
    controller
        .open_branch_menu(main_idx)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(controller.execute_branch_menu_action(BranchMenuAction::Delete).is_err());

    // Selecting a non-current branch and deleting via rail opens confirm dialog and deletes it.
    controller.select_ref_index_async(feature_idx);
    assert_eq!(controller.selected_ref_index(), Some(feature_idx));
    controller
        .request_delete_selected_ref()
        .unwrap_or_else(|e| panic!("delete confirm failed: {e}"));
    assert!(controller.branch_delete_confirm().is_some());
    controller
        .confirm_branch_delete()
        .unwrap_or_else(|e| panic!("confirm delete failed: {e}"));
    let _ = controller.drain_async_git_until_idle(Duration::from_secs(5));
    let branches = repo.git(&["branch", "--list", "feature/demo"]);
    assert!(branches.trim().is_empty(), "feature/demo should be deleted");
}

#[test]
fn w22_focus_refs_filter_and_console_tab_hide_show_route_through_shell() {
    let repo = TempRepo::new("w22-shell-routes");
    repo.write("a.txt", "hello\n");
    repo.commit("init");

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime(
        &WorkbenchSettings::new(),
        host,
        &repo.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    let state_of = |s: &crate::fixture::WorkbenchSession<HeadlessHost>| {
        s.runtime
            .state()
            .unwrap_or_else(|e| panic!("state error: {e}"))
            .0
            .shell
            .clone()
    };
    assert!(!state_of(&session).w6.git_log_refs_filter_focused);
    session
        .dispatch_message(WorkbenchMsg::GitLogSelectBranch(
            GitLogController::ref_focus_refs_filter_payload(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state_of(&session).w6.git_log_refs_filter_focused);

    // Hide Console tab flips git_console=false and console_tab_hidden=true.
    session
        .dispatch_message(WorkbenchMsg::GitConsole)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state_of(&session).git_console);
    session
        .dispatch_message(WorkbenchMsg::GitLogSelectBranch(
            GitLogController::ref_hide_console_tab_payload(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state_of(&session).git_console);
    assert!(
        session
            .controller
            .borrow()
            .git_log()
            .is_console_tab_hidden()
    );

    // Reopen Console tab flips git_console=true and console_tab_hidden=false.
    session
        .dispatch_message(WorkbenchMsg::GitLogSelectBranch(
            GitLogController::ref_show_console_tab_payload(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state_of(&session).git_console);
    assert!(
        !session
            .controller
            .borrow()
            .git_log()
            .is_console_tab_hidden()
    );
}
