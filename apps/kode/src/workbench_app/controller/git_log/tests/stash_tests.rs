// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 36 integration tests for the Git Stash / Unstash modal workflow,
//! Command Palette stash entries, Toast severity classification, and hardened
//! `Cherry-Pick` / `Revert Commit` conflict detection & banner refresh.

use std::time::Duration;

use kode_git::RepoOpState;

use super::TempRepo;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::emit::bottom::git_log::log_models::{
    CommitMenuAction, StashDialogMode, StashPreviewState,
};
use crate::workbench_app::quick_open::QuickOpenAction;
use crate::workbench_app::quick_open::commands_catalog::resolved_commands;
use crate::workbench_app::services::notification_classify::classify_legacy_notice;
use crate::workbench_app::services::notifications::ToastSeverity;

fn drain_and_assert_toast(ctrl: &mut GitLogController, expected: ToastSeverity, needle: &str) {
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    let toasts = ctrl.take_async_toasts();
    let notices = ctrl.take_async_notices();
    let toast_ok = toasts
        .iter()
        .any(|(sev, msg)| *sev == expected && msg.contains(needle));
    let notice_ok = notices
        .iter()
        .any(|n| classify_legacy_notice(n) == expected && n.contains(needle));
    assert!(
        toast_ok || notice_ok,
        "expected {expected:?} toast containing {needle:?}, got toasts={toasts:?} notices={notices:?}"
    );
}

fn assert_structured_toast(ctrl: &mut GitLogController, expected: ToastSeverity, needle: &str) {
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    let toasts = ctrl.take_async_toasts();
    let _ = ctrl.take_async_notices();
    assert!(
        toasts
            .iter()
            .any(|(sev, msg)| *sev == expected && msg.contains(needle)),
        "expected structured {expected:?} toast containing {needle:?}, got {toasts:?}"
    );
}

fn push_via_modal(ctrl: &mut GitLogController, temp: &TempRepo, message: &str) {
    ctrl.open_stash_push_modal(temp.dir.clone());
    ctrl.stash_modal_push_text(message);
    let _ = ctrl
        .confirm_stash_push_async()
        .unwrap_or_else(|e| panic!("push failed: {e}"));
    drain_and_assert_toast(ctrl, ToastSeverity::Success, message);
}

fn find_commit_handle(ctrl: &GitLogController, oid: &str) -> kode_git::CommitHandle {
    ctrl.git_log_projection()
        .commits
        .iter()
        .find(|c| c.oid.as_str() == oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("commit {oid} missing from graph"))
}

fn assert_unstash_len(ctrl: &GitLogController, expected: usize) {
    match ctrl.stash_modal().map(|m| &m.mode) {
        Some(StashDialogMode::Unstash { entries, .. }) => assert_eq!(entries.len(), expected),
        other => panic!("expected Unstash mode with {expected} entries, got {other:?}"),
    }
}

#[test]
fn command_palette_registers_git_stash_commands_with_localized_labels() {
    let cmds = resolved_commands();
    assert_eq!(
        cmds.iter().find(|c| c.id == "git.stash_changes").map(|c| c.action),
        Some(QuickOpenAction::GitStashChanges)
    );
    assert_eq!(
        cmds.iter().find(|c| c.id == "git.stash_pop_latest").map(|c| c.action),
        Some(QuickOpenAction::GitPopLatestStash)
    );
    assert_eq!(
        cmds.iter().find(|c| c.id == "git.unstash_changes").map(|c| c.action),
        Some(QuickOpenAction::GitUnstashChanges)
    );
    let en = include_str!("../../../../../../../crates/kode_core/locales/en-US/commands.ftl");
    let zh = include_str!("../../../../../../../crates/kode_core/locales/zh-CN/commands.ftl");
    for key in ["cmd-git-stash-changes", "cmd-git-stash-pop-latest", "cmd-git-unstash-changes"] {
        assert!(en.contains(key), "missing {key} in en-US commands.ftl");
        assert!(zh.contains(key), "missing {key} in zh-CN commands.ftl");
    }
}

#[test]
fn stash_modal_push_apply_pop_drop_workflow_on_real_repo() {
    let temp = TempRepo::new("w36-stash-modal");
    temp.write("notes.txt", "base\n");
    temp.commit("initial");

    let mut ctrl = GitLogController::new(temp.dir.clone());
    temp.write("notes.txt", "wip change\n");
    temp.write("untracked.txt", "scratch\n");

    push_via_modal(&mut ctrl, &temp, "w36 save");
    assert!(ctrl.take_pending_buffer_reload());
    assert_eq!(std::fs::read_to_string(temp.dir.join("notes.txt")).unwrap_or_default(), "base\n");
    assert!(!temp.dir.join("untracked.txt").exists());

    ctrl.open_unstash_modal(temp.dir.clone()).unwrap_or_else(|e| panic!("open unstash: {e}"));
    assert_unstash_len(&ctrl, 1);

    let _ = ctrl.apply_selected_stash_async().unwrap_or_else(|e| panic!("apply failed: {e}"));
    assert_structured_toast(&mut ctrl, ToastSeverity::Success, "stash@{0}");
    assert!(ctrl.take_pending_buffer_reload());
    assert_eq!(std::fs::read_to_string(temp.dir.join("notes.txt")).unwrap_or_default(), "wip change\n");
    assert_unstash_len(&ctrl, 1);
    assert!(
        ctrl.console.entries().iter().any(|e| e.command_label.contains("stash apply stash@{0}") && e.exit_code == Some(0)),
        "expected console log for stash apply, got {:?}",
        ctrl.console.entries()
    );

    temp.git(&["checkout", "--", "notes.txt"]);
    let _ = std::fs::remove_file(temp.dir.join("untracked.txt"));
    let _ = ctrl.pop_selected_stash_async().unwrap_or_else(|e| panic!("pop failed: {e}"));
    assert_structured_toast(&mut ctrl, ToastSeverity::Success, "stash@{0}");
    assert!(ctrl.take_pending_buffer_reload());
    assert_unstash_len(&ctrl, 0);
    assert!(
        ctrl.console.entries().iter().any(|e| e.command_label.contains("stash pop stash@{0}") && e.exit_code == Some(0)),
        "expected console log for stash pop, got {:?}",
        ctrl.console.entries()
    );

    ctrl.cancel_stash_modal();
    push_via_modal(&mut ctrl, &temp, "to drop");
    ctrl.open_unstash_modal(temp.dir.clone()).unwrap_or_else(|e| panic!("open unstash 2: {e}"));
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    // First Drop click arms confirmation without deleting the stash.
    ctrl.arm_drop_selected_stash().unwrap_or_else(|e| panic!("arm drop failed: {e}"));
    assert!(ctrl.stash_modal().is_some_and(|m| m.is_confirming_drop("stash@{0}")));
    assert!(ctrl.confirm_drop_selected_stash_async().is_ok());
    assert_structured_toast(&mut ctrl, ToastSeverity::Success, "stash@{0}");
    assert_unstash_len(&ctrl, 0);
    assert!(
        ctrl.console.entries().iter().any(|e| e.command_label.contains("stash drop stash@{0}") && e.exit_code == Some(0)),
        "expected console log for stash drop, got {:?}",
        ctrl.console.entries()
    );
}

fn assert_loaded_preview(
    ctrl: &GitLogController,
    expected_selector: &str,
    expected_path: &str,
    expected_stats: (usize, usize),
) {
    match ctrl.stash_modal().and_then(|m| m.preview_state()) {
        Some(StashPreviewState::Loaded {
            selector,
            files,
            total_added,
            total_deleted,
            ..
        }) => {
            assert_eq!(selector, expected_selector);
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path, expected_path);
            assert_eq!((*total_added, *total_deleted), expected_stats);
        }
        other => panic!("expected loaded preview for {expected_selector}, got {other:?}"),
    }
}

#[test]
fn unstash_multi_stash_preview_and_safe_drop_confirmation() {
    let temp = TempRepo::new("w52-stash-preview");
    temp.write("alpha.txt", "a1\n");
    temp.write("beta.txt", "b1\n");
    temp.commit("initial");

    let mut ctrl = GitLogController::new(temp.dir.clone());
    // Older stash (becomes stash@{1}) touches only alpha.txt.
    temp.write("alpha.txt", "a1\na2\na3\n");
    push_via_modal(&mut ctrl, &temp, "older alpha");
    // Newer stash (stash@{0}) touches only beta.txt.
    temp.write("beta.txt", "b-updated\n");
    push_via_modal(&mut ctrl, &temp, "newer beta");

    let hash_closed = ctrl.overlay_impact_hash();
    ctrl.open_unstash_modal(temp.dir.clone()).unwrap_or_else(|e| panic!("open unstash: {e}"));
    assert_unstash_len(&ctrl, 2);
    let hash_loading = ctrl.overlay_impact_hash();
    assert_ne!(hash_closed, hash_loading);

    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    let hash_loaded_0 = ctrl.overlay_impact_hash();
    assert_ne!(hash_loading, hash_loaded_0, "overlay hash must change when preview arrives");
    assert_loaded_preview(&ctrl, "stash@{0}", "beta.txt", (1, 1));

    // Select stash@{1} -> preview loads distinct alpha.txt stats.
    ctrl.stash_modal_select_index(1);
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    let hash_loaded_1 = ctrl.overlay_impact_hash();
    assert_ne!(hash_loaded_0, hash_loaded_1);
    assert_loaded_preview(&ctrl, "stash@{1}", "alpha.txt", (2, 0));

    // Calling confirm without arming fails and leaves both stashes intact.
    assert!(ctrl.confirm_drop_selected_stash_async().is_err());
    assert_unstash_len(&ctrl, 2);

    // Arm drop via sentinel, verify confirm state & overlay hash update, then cancel.
    assert!(ctrl.handle_stash_sentinel_payload(GitLogController::ref_stash_drop_selected_payload()));
    assert!(ctrl.stash_modal().is_some_and(|m| m.is_confirming_drop("stash@{1}")));
    assert_ne!(hash_loaded_1, ctrl.overlay_impact_hash());
    assert!(ctrl.handle_stash_sentinel_payload(GitLogController::ref_stash_cancel_drop_payload()));
    assert!(ctrl.stash_modal().is_some_and(|m| !m.is_confirming_drop("stash@{1}")));
    assert_unstash_len(&ctrl, 2);

    // Selection change clears armed drop confirmation.
    ctrl.arm_drop_selected_stash().unwrap_or_else(|e| panic!("arm drop: {e}"));
    ctrl.stash_modal_select_index(0);
    assert!(ctrl.stash_modal().is_some_and(|m| !m.is_confirming_drop("stash@{1}")));

    // Re-select stash@{1}, arm, and confirm: drops only stash@{1}, keeps stash@{0}.
    ctrl.stash_modal_select_index(1);
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    ctrl.arm_drop_selected_stash().unwrap_or_else(|e| panic!("arm drop 2: {e}"));
    let _ = ctrl.confirm_drop_selected_stash_async().unwrap_or_else(|e| panic!("confirm drop: {e}"));
    assert_structured_toast(&mut ctrl, ToastSeverity::Success, "stash@{1}");
    assert_unstash_len(&ctrl, 1);
    let remaining = temp.git(&["stash", "list"]);
    assert!(remaining.contains("newer beta"), "expected newer beta preserved, got {remaining:?}");
    assert!(!remaining.contains("older alpha"), "expected older alpha dropped, got {remaining:?}");
    let expected_repo_name = temp.dir.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    assert!(
        ctrl.console.entries().iter().any(|e| {
            e.command_label.contains("stash drop stash@{1}")
                && e.repo_name == expected_repo_name
                && e.exit_code == Some(0)
        }),
        "expected repo-attributed console entry for stash drop, got {:?}",
        ctrl.console.entries()
    );
}

#[test]
fn unstash_pop_conflict_preserves_stash_and_emits_warning_toast() {
    let temp = TempRepo::new("w52-stash-conflict");
    temp.write("shared.txt", "base\n");
    temp.commit("base");

    let mut ctrl = GitLogController::new(temp.dir.clone());
    temp.write("shared.txt", "stash side\n");
    push_via_modal(&mut ctrl, &temp, "conflicting stash");

    // Advance HEAD on the same line so applying stash produces a merge conflict.
    temp.write("shared.txt", "head side\n");
    temp.commit("advance main");

    ctrl.open_unstash_modal(temp.dir.clone()).unwrap_or_else(|e| panic!("open unstash: {e}"));
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    let _ = ctrl.pop_selected_stash_async().unwrap_or_else(|e| panic!("pop conflict: {e}"));
    assert_structured_toast(&mut ctrl, ToastSeverity::Warning, "shared.txt");
    assert!(ctrl.take_pending_buffer_reload());
    assert_unstash_len(&ctrl, 1);
}

#[test]
fn cherry_pick_and_revert_menu_surface_success_and_conflict_banner() {
    let temp = TempRepo::new("w36-cp-rev");
    temp.write("shared.txt", "line1\n");
    temp.commit("base");
    let base_oid = temp.git(&["rev-parse", "HEAD"]).trim().to_owned();

    temp.git(&["checkout", "-b", "topic"]);
    temp.write("clean.txt", "topic clean\n");
    temp.commit("clean topic commit");
    let clean_oid = temp.git(&["rev-parse", "HEAD"]).trim().to_owned();
    temp.write("shared.txt", "topic conflict\n");
    temp.commit("conflict topic commit");
    let conflict_oid = temp.git(&["rev-parse", "HEAD"]).trim().to_owned();

    temp.git(&["checkout", "main"]);
    temp.write("shared.txt", "main conflict\n");
    temp.commit("main commit");
    assert_ne!(temp.git(&["rev-parse", "HEAD"]).trim(), base_oid);

    let mut ctrl = GitLogController::new(temp.dir.clone());
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    let _ = ctrl.take_async_notices();

    let clean_handle = find_commit_handle(&ctrl, &clean_oid);
    ctrl.open_commit_menu(clean_handle).unwrap_or_else(|e| panic!("open menu: {e}"));
    let _ = ctrl.execute_commit_menu_action(CommitMenuAction::CherryPick).unwrap_or_else(|e| panic!("{e}"));
    drain_and_assert_toast(&mut ctrl, ToastSeverity::Success, &clean_oid[..7]);
    assert!(ctrl.take_pending_buffer_reload());
    assert!(temp.dir.join("clean.txt").is_file());

    let conflict_handle = find_commit_handle(&ctrl, &conflict_oid);
    ctrl.open_commit_menu(conflict_handle).unwrap_or_else(|e| panic!("open conflict menu: {e}"));
    let _ = ctrl.execute_commit_menu_action(CommitMenuAction::CherryPick).unwrap_or_else(|e| panic!("{e}"));
    drain_and_assert_toast(&mut ctrl, ToastSeverity::Error, "shared.txt");
    assert!(ctrl.take_pending_buffer_reload());
    assert_eq!(ctrl.repo_op_state(), RepoOpState::CherryPick);
    assert!(ctrl.repo_op_banner().is_some_and(|b| b.conflict_paths.iter().any(|p| p == "shared.txt")));

    let _ = ctrl.abort_repo_op().unwrap_or_else(|e| panic!("abort: {e}"));
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(20));
    assert_eq!(ctrl.repo_op_state(), RepoOpState::Normal);
    assert!(ctrl.repo_op_banner().is_none());

    let head_handle = ctrl.git_log_projection().commits[0].handle;
    ctrl.open_commit_menu(head_handle).unwrap_or_else(|e| panic!("open head menu: {e}"));
    let _ = ctrl.execute_commit_menu_action(CommitMenuAction::RevertCommit).unwrap_or_else(|e| panic!("{e}"));
    drain_and_assert_toast(&mut ctrl, ToastSeverity::Success, "Reverted");
    assert!(!temp.dir.join("clean.txt").exists());
}
