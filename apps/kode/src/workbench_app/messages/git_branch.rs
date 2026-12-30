// @author kongweiguang
#![deny(unsafe_code)]

//! Branch merge and preflight-checked delete / force-delete (`-D`) reducer helpers for Wave 9 / Wave E.

use kode_core::i18n::ArgValue;

use super::{WorkbenchState, lookup_interned};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{feedback, reduce};
use crate::workbench_app::services::notifications::ToastSeverity;

/// Publishes a localized branch operation toast and marks it bridged to avoid duplicates.
fn push_branch_toast(state: &mut WorkbenchState, severity: ToastSeverity, body: &str) {
    state.shell.notifications.push_bridged_notice(
        severity,
        body,
        "git-branches",
        feedback::current_epoch_ms(),
    );
}

/// Executes a preflight-validated branch merge into `HEAD`.
pub(super) fn reduce_branch_merge(state: &mut WorkbenchState, ref_id: u64) -> Result<(), String> {
    let Some(full_ref) = lookup_interned(state, ref_id) else {
        return Ok(());
    };
    let outcome_res = reduce::controller_mut(state)?.merge_branch_checked(&full_ref);
    let outcome = match outcome_res {
        Ok(outcome) => outcome,
        Err(err) => {
            push_branch_toast(state, ToastSeverity::Error, &err);
            return Err(err);
        }
    };
    let (severity, notice) = match outcome {
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::AlreadyUpToDate => {
            (ToastSeverity::Info, tr("git-merge-up-to-date"))
        }
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::Merged {
            summary,
        } => {
            let text = if summary.is_empty() {
                tr("git-merge-done")
            } else {
                tr_args("git-merge-done-detail", &[("detail", ArgValue::Str(&summary))])
            };
            (ToastSeverity::Success, text)
        }
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::Conflict {
            paths,
        } => (
            ToastSeverity::Warning,
            tr_args(
                "git-merge-conflicts",
                &[("count", ArgValue::Int(paths.len() as i64))],
            ),
        ),
    };
    let _ = reduce::with_controller(state, |c| {
        c.request_git_async_refresh();
        c.git_log_mut().spawn_log_reload_async();
        let _ = c.reload_open_buffers_after_checkout();
        Ok(())
    });
    state.shell.w6.branch_menu_ref = None;
    push_branch_toast(state, severity, &notice);
    state.shell.notice = Some(notice);
    Ok(())
}

/// Runs preflight validation before deleting a local branch, honoring explicit `force` (`-D`).
pub(super) fn reduce_branch_delete(
    state: &mut WorkbenchState,
    ref_id: u64,
    force: bool,
) -> Result<(), String> {
    let Some(full_ref) = lookup_interned(state, ref_id) else {
        return Ok(());
    };
    let preflight = reduce::controller_mut(state)?.preflight_delete_branch(&full_ref);
    if !preflight.allowed {
        let reason = preflight
            .reject_reason
            .unwrap_or_else(|| tr("git-branch-delete-rejected"));
        push_branch_toast(state, ToastSeverity::Error, &reason);
        return Err(reason);
    }
    if !preflight.is_merged && !force {
        let warning = preflight.warning.unwrap_or_else(|| {
            tr_args(
                "git-branch-not-merged-warn",
                &[("branch", ArgValue::Str(&preflight.branch))],
            )
        });
        push_branch_toast(state, ToastSeverity::Warning, &warning);
        state.shell.notice = Some(warning);
        return Ok(());
    }
    let delete_res = reduce::controller_mut(state)?.delete_branch_checked(&full_ref, force);
    let name = match delete_res {
        Ok(name) => name,
        Err(err) => {
            push_branch_toast(state, ToastSeverity::Error, &err);
            return Err(err);
        }
    };
    let _ = reduce::with_controller(state, |c| {
        c.request_git_async_refresh();
        c.git_log_mut().spawn_log_reload_async();
        Ok(())
    });
    state.shell.w6.branch_menu_ref = None;
    let notice = if force {
        tr_args("git-branch-deleted-force", &[("name", ArgValue::Str(&name))])
    } else {
        tr_args("git-branch-deleted", &[("name", ArgValue::Str(&name))])
    };
    push_branch_toast(state, ToastSeverity::Success, &notice);
    state.shell.notice = Some(notice);
    Ok(())
}

/// Adjusts the virtual scroll offset of the topbar Branch Picker Popover.
pub(super) fn reduce_branch_scroll_page(state: &mut WorkbenchState, delta: i64) {
    let next = if delta < 0 {
        state
            .shell
            .w6
            .branch_scroll_offset
            .saturating_sub(delta.unsigned_abs() as usize)
    } else {
        state
            .shell
            .w6
            .branch_scroll_offset
            .saturating_add(delta as usize)
    };
    state.shell.w6.branch_scroll_offset = next;
}

/// Toggles a branch favorite star and persists `<common_dir>/kode-branch-prefs.json` atomically.
pub(super) fn reduce_branch_toggle_favorite(
    state: &mut WorkbenchState,
    ref_id: u64,
) -> Result<(), String> {
    let Some(full_ref) = lookup_interned(state, ref_id) else {
        return Ok(());
    };
    let starred = state.shell.w6.branch_prefs.toggle_favorite(&full_ref);
    let root = reduce::controller_mut(state)?.active_branch_repo_root();
    if let Ok(repo) = kode_git::GitCliRepo::open(&root) {
        state
            .shell
            .w6
            .branch_prefs
            .save_to_common_dir(repo.common_dir())
            .map_err(|err| err.to_string())?;
    }
    state.shell.notice = Some(if starred {
        tr_args("git-branch-favorite-added", &[("ref", ArgValue::Str(&full_ref))])
    } else {
        tr_args("git-branch-favorite-removed", &[("ref", ArgValue::Str(&full_ref))])
    });
    Ok(())
}

/// Executes `git rebase <target>` onto the current branch and surfaces conflicts in 3-Way Merge.
pub(super) fn reduce_branch_rebase(state: &mut WorkbenchState, ref_id: u64) -> Result<(), String> {
    let Some(full_ref) = lookup_interned(state, ref_id) else {
        return Ok(());
    };
    let target = full_ref
        .strip_prefix("refs/heads/")
        .or_else(|| full_ref.strip_prefix("refs/remotes/"))
        .unwrap_or(&full_ref)
        .to_owned();
    let root = reduce::controller_mut(state)?.active_branch_repo_root();
    let repo = kode_git::GitCliRepo::open(&root).map_err(|err| err.to_string())?;
    let current = kode_git::list_branches(&repo)
        .ok()
        .and_then(|list| list.local().iter().find(|b| b.is_current()).map(|b| b.name().to_owned()))
        .unwrap_or_else(|| "HEAD".to_owned());
    if current == target {
        return Err(format!("Cannot rebase '{current}' onto itself")); // I18N-ALLOW: pending Gate 4 shared FTL key
    }
    let outcome = kode_git::rebase_branch_onto(&repo, &target).map_err(|err| err.to_string())?;
    state.shell.w6.branch_menu_ref = None;
    state.shell.close_popup();
    match outcome {
        kode_git::RebaseOntoOutcome::UpToDate => {
            state.shell.notice = Some(format!("'{current}' is already up to date with '{target}'")); // I18N-ALLOW: pending Gate 4 shared FTL key
        }
        kode_git::RebaseOntoOutcome::Completed { .. } => {
            let mut c = reduce::controller_mut(state)?;
            c.request_git_async_refresh();
            c.git_log_mut().spawn_log_reload_async();
            drop(c);
            state.shell.notice = Some(format!("Rebased '{current}' onto '{target}'")); // I18N-ALLOW: pending Gate 4 shared FTL key
        }
        kode_git::RebaseOntoOutcome::Conflict { conflict_paths, .. } => {
            let mut c = reduce::controller_mut(state)?;
            c.request_git_async_refresh();
            c.git_log_mut().spawn_log_reload_async();
            if let Some(first) = conflict_paths.first() {
                let _ = c
                    .git_log_mut()
                    .open_diff_path(first, kode_git::DiffCompareMode::IndexVsWorktree);
                c.git_log_mut().sync_active_merge_session();
                c.sync_diff_active();
            }
            drop(c);
            state.shell.notice = Some(format!(
                "Rebase '{current}' onto '{target}' hit {} conflict(s): {}", // I18N-ALLOW: pending Gate 4 shared FTL key
                conflict_paths.len(),
                conflict_paths.join(", ")
            ));
        }
    }
    Ok(())
}

/// Toggles the expanded panel-style submenu or dispatches a tagged Wave 22 branch action.
pub(super) fn reduce_branch_toggle_menu(state: &mut WorkbenchState, raw_id: u64) {
    if let Ok(true) =
        crate::workbench_app::controller::git_commit::branch_ops::w22_actions::dispatch_tagged_branch_action(
            state, raw_id,
        )
    {
        return;
    }
    let Some(full_ref) = lookup_interned(state, raw_id) else {
        return;
    };
    if state.shell.w6.branch_menu_ref.as_deref() == Some(full_ref.as_str()) {
        state.shell.w6.branch_menu_ref = None;
    } else {
        state.shell.w6.branch_menu_ref = Some(full_ref);
    }
}

/// Checks out a tag/revision from the filter box, or opens the inline Checkout Tag/Ref form.
pub(super) fn reduce_branch_checkout_tag(state: &mut WorkbenchState) -> Result<(), String> {
    let query = state.shell.branch_filter.trim().to_owned();
    if query.is_empty() {
        crate::workbench_app::controller::git_commit::branch_ops::w22_actions::open_checkout_tag_form(
            state,
        );
        return Ok(());
    }
    let root = reduce::controller_mut(state)?.active_branch_repo_root();
    crate::workbench_app::controller::git_commit::branch_ops::w22_actions::execute_checkout_ref(
        &root, &query,
    )
    .map_err(|err| format!("checkout failed: {err}"))?;
    let mut c = reduce::controller_mut(state)?;
    c.sync_branch_label_from_head();
    c.request_git_async_refresh();
    c.git_log_mut().spawn_log_reload_async();
    drop(c);
    state.shell.w6.branch_menu_ref = None;
    state.shell.branch_flow.reset_popup_nav();
    state.shell.branch_filter.clear();
    state.shell.close_popup();
    state.shell.notice = Some(tr_args(
        "git-branch-switched",
        &[("name", ArgValue::Str(&query))],
    ));
    Ok(())
}

/// Opens the inline New Worktree form targeting the active sub-repository.
pub(super) fn reduce_branch_open_worktrees(state: &mut WorkbenchState) -> Result<(), String> {
    crate::workbench_app::controller::git_commit::branch_ops::w22_actions::open_new_worktree_form(
        state,
    );
    Ok(())
}
