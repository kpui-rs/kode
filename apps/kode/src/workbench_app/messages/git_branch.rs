// @author kongweiguang
#![deny(unsafe_code)]

//! Branch merge and preflight-checked delete / force-delete (`-D`) reducer helpers for Wave 9 / Wave E.

use kode_core::i18n::ArgValue;

use super::{WorkbenchState, lookup_interned};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::reduce;

/// Executes a preflight-validated branch merge into `HEAD`.
pub(super) fn reduce_branch_merge(state: &mut WorkbenchState, ref_id: u64) -> Result<(), String> {
    let Some(full_ref) = lookup_interned(state, ref_id) else {
        return Ok(());
    };
    let outcome = reduce::controller_mut(state)?.merge_branch_checked(&full_ref)?;
    let notice = match outcome {
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::AlreadyUpToDate => {
            tr("git-merge-up-to-date")
        }
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::Merged {
            summary,
        } => {
            if summary.is_empty() {
                tr("git-merge-done")
            } else {
                tr_args("git-merge-done-detail", &[("detail", ArgValue::Str(&summary))])
            }
        }
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::Conflict {
            paths,
        } => tr_args(
            "git-merge-conflicts",
            &[("count", ArgValue::Int(paths.len() as i64))],
        ),
    };
    let _ = reduce::with_controller(state, |c| c.git_log_mut().refresh());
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
        return Err(preflight
            .reject_reason
            .unwrap_or_else(|| tr("git-branch-delete-rejected")));
    }
    if !preflight.is_merged && !force {
        let warning = preflight.warning.unwrap_or_else(|| {
            tr_args(
                "git-branch-not-merged-warn",
                &[("branch", ArgValue::Str(&preflight.branch))],
            )
        });
        state.shell.notice = Some(warning);
        return Ok(());
    }
    let name = reduce::controller_mut(state)?.delete_branch_checked(&full_ref, force)?;
    let _ = reduce::with_controller(state, |c| c.git_log_mut().refresh());
    state.shell.notice = Some(if force {
        tr_args("git-branch-deleted-force", &[("name", ArgValue::Str(&name))])
    } else {
        tr_args("git-branch-deleted", &[("name", ArgValue::Str(&name))])
    });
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
    let root = reduce::controller_mut(state)?.workspace_root_str();
    if let Ok(repo) = kode_git::GitCliRepo::open(std::path::Path::new(&root)) {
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

/// Lists real linked worktrees for the active repository via `kode_git::list_worktrees`.
pub(super) fn reduce_branch_open_worktrees(state: &mut WorkbenchState) -> Result<(), String> {
    let root = reduce::controller_mut(state)?.workspace_root_str();
    let repo =
        kode_git::GitCliRepo::open(std::path::Path::new(&root)).map_err(|err| err.to_string())?;
    let worktrees = kode_git::list_worktrees(&repo).map_err(|err| err.to_string())?;
    let detached = tr("git-branch-detached");
    let summary: Vec<String> = worktrees
        .iter()
        .map(|wt| format!("{} ({})", wt.dir_name(), wt.short_branch().unwrap_or(&detached)))
        .collect();
    let list = summary.join(", ");
    state.shell.close_popup();
    state.shell.notice = Some(tr_args(
        "git-branch-worktrees-summary",
        &[
            ("count", ArgValue::Int(worktrees.len() as i64)),
            ("list", ArgValue::Str(&list)),
        ],
    ));
    Ok(())
}
