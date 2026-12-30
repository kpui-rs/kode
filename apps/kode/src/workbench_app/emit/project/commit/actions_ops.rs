// @author kongweiguang
#![deny(unsafe_code)]

//! Real Git and filesystem executors for Wave E Commit panel actions.

use kode_core::i18n::ArgValue;
use kode_git::{PushExecutionPlan, PushOutcome, UndoLastCommitPlan, plan_push_execution, plan_undo_last_commit};

use crate::workbench_app::controller::git_commit::quick_ops::AmendDraftState;
use crate::workbench_app::controller::git_commit::{CommitExecution, CommitPushMode};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PendingPushRetry;

pub(crate) use super::multi_repo_actions::{active_repo_root, repo_rel_to_workspace_rel};

/// Refreshes the cached `UndoRepoSnapshot` in `shell.commit_composer` from the live repo.
pub(crate) fn refresh_undo_snapshot(state: &mut WorkbenchState) {
    let snap = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.inspect_undo_last_commit().map(|(_, s)| s));
    state.shell.commit_composer.undo_snapshot = snap;
}

/// Selects `HeadVsIndex` for staged-only files so clicking them displays staged hunks
/// instead of an identical Index-vs-Worktree view (`+0 -0`).
pub(crate) const fn preferred_diff_mode_for_entry(
    stage_state: Option<kode_git::StageCheckState>,
) -> kode_git::DiffCompareMode {
    match stage_state {
        Some(kode_git::StageCheckState::Conflict) => kode_git::DiffCompareMode::Conflict,
        Some(kode_git::StageCheckState::FullyStaged) => kode_git::DiffCompareMode::HeadVsIndex,
        _ => kode_git::DiffCompareMode::IndexVsWorktree,
    }
}

/// Opens the best-matching Diff viewer mode for a Commit tree path ID.
pub(super) fn open_commit_file_diff(
    state: &mut WorkbenchState,
    path_id: u64,
) -> Result<(), String> {
    let path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    let Some(rel_path) = path else {
        return Ok(());
    };
    state.shell.commit_drawers.tree_nav.select_path(&rel_path);
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let mode = preferred_diff_mode_for_entry(controller.stage_state_for(&rel_path));
    controller.git_log_mut().open_diff_path(&rel_path, mode)?;
    controller.sync_diff_active();
    Ok(())
}

/// Dispatches `git pull --rebase` or `git pull --no-rebase` asynchronously on the worker pool.
pub(super) fn run_diverged_git_action(
    state: &mut WorkbenchState,
    args: &[&str],
    op_label: &str,
    ok_notice: &str,
) -> Result<(), String> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .spawn_commit_git_op(owned, op_label.to_owned(), ok_notice.to_owned())?;
    state.shell.update_prompt = None;
    state.shell.notice = Some(tr_args("git-op-running-bg", &[("op", ArgValue::Str(op_label))]));
    Ok(())
}

/// Dispatches a guarded `git push --force-with-lease <remote> <branch>` asynchronously.
pub(super) fn run_force_with_lease_push(state: &mut WorkbenchState) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (remote, branch) = controller.resolve_commit_push_target()?;
    let args = [
        ("remote", ArgValue::Str(&remote)),
        ("branch", ArgValue::Str(&branch)),
    ];
    controller.spawn_commit_git_op(
        vec![
            "push".to_owned(),
            "--force-with-lease".to_owned(),
            remote.clone(),
            branch.clone(),
        ],
        tr_args("git-force-push-label", &args),
        tr_args("git-force-push-done", &args),
    )?;
    state.shell.update_prompt = None;
    state.shell.notice = Some(tr_args("git-force-push-bg", &args));
    Ok(())
}

/// Commits only already-staged index content while preserving unstaged worktree edits.
pub(super) fn commit_staged_only(state: &mut WorkbenchState) -> Result<(), String> {
    let composer_text = state.shell.commit_composer.text();
    let message = if !composer_text.is_empty() {
        composer_text.to_owned()
    } else {
        state.shell.commit_message.clone()
    };
    let amend = state.shell.commit_composer.amend;
    let opts = crate::workbench_app::controller::git_commit::pre_commit::PreCommitOptions {
        trim_trailing_ws: state.shell.commit_composer.reformat_changed,
        ensure_final_newline: state.shell.commit_composer.ensure_final_newline,
    };
    if !message.trim().is_empty() && opts.any_enabled() {
        let root = active_repo_root(state)?;
        let summary = crate::workbench_app::controller::git_commit::pre_commit::apply_pre_commit_checks(
            &root, opts,
        )?;
        if summary.modified_files > 0
            && let Ok(mut controller) = state.controller.try_borrow_mut()
        {
            controller.refresh_git_state();
        }
    }
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .commit_and_optionally_push(&message, amend, CommitPushMode::CommitOnly)?;
    state.shell.commit_prompt = None;
    state.shell.commit_composer.clear_after_commit(&message);
    state.shell.commit_message.clear();
    state.shell.commit_amend = false;
    state.amend_draft = AmendDraftState::default();
    state.shell.commit_drawers.recent_commits.clear();
    use crate::workbench_app::controller::git_commit::apply::{
        format_committed_notice, invalidate_and_refresh_editor_gutter, push_commit_toast,
    };
    use crate::workbench_app::services::notifications::ToastSeverity;
    match outcome {
        CommitExecution::Committed { oid, pushed } => {
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = None;
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            let notice = format_committed_notice(short, &message, pushed);
            push_commit_toast(state, ToastSeverity::Success, &notice);
        }
        CommitExecution::HookModified { oid, warning } => {
            state.shell.pending_push_retry = None;
            state.shell.commit_warning = Some(warning);
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            let notice = tr_args("git-commit-staged-hook", &[("short", ArgValue::Str(short))]);
            push_commit_toast(state, ToastSeverity::Warning, &notice);
        }
        CommitExecution::CommittedPushPending { oid, remote, branch, reason, rejected } => {
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = Some(PendingPushRetry {
                oid: oid.as_str().to_owned(), remote, branch, reason: reason.clone(), rejected,
            });
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            let notice = tr_args(
                "git-commit-push-pending",
                &[("short", ArgValue::Str(short)), ("reason", ArgValue::Str(&reason))],
            );
            push_commit_toast(state, ToastSeverity::Warning, &notice);
        }
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.git_log_mut().refresh_after_commit_async(None);
    }
    let _ = crate::workbench_app::controller::git_multi_repo::sync_git_multi_ui(state);
    invalidate_and_refresh_editor_gutter(state);
    refresh_undo_snapshot(state);
    Ok(())
}

/// Evaluates real repo guards and executes `git reset --soft HEAD~1` (or prompts on root commit).
pub(super) fn undo_last_commit(state: &mut WorkbenchState) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (inputs, snapshot) = controller
        .inspect_undo_last_commit()
        .ok_or_else(|| tr("git-repo-unavailable"))?;
    if !controller.commit_repo_op_state().is_normal() {
        drop(controller);
        state.shell.commit_composer.undo_snapshot = Some(snapshot);
        return Err(tr("git-undo-busy"));
    }
    match plan_undo_last_commit(inputs) {
        UndoLastCommitPlan::Hidden => {
            drop(controller);
            state.shell.commit_composer.undo_snapshot = Some(snapshot);
            Err(tr("git-undo-hidden"))
        }
        UndoLastCommitPlan::RootCommitDisabled { tooltip } => {
            drop(controller);
            state.shell.commit_composer.undo_snapshot = Some(snapshot);
            state.shell.commit_composer.undo_root_confirm_open = true;
            state.shell.notice = Some(tooltip.to_owned());
            Ok(())
        }
        UndoLastCommitPlan::SoftResetHeadParent { .. } => {
            controller.spawn_commit_git_op(
                vec![
                    "reset".to_owned(),
                    "--soft".to_owned(),
                    "HEAD~1".to_owned(),
                ],
                tr("git-undo-soft-label"),
                tr("git-undo-soft-done"),
            )?;
            drop(controller);
            state.shell.notice = Some(tr("git-undo-soft-bg"));
            Ok(())
        }
    }
}

/// Deletes `HEAD` ref asynchronously to unwind a verified root commit.
pub(super) fn confirm_undo_root_commit(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_composer.undo_root_confirm_open = false;
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    if !controller.has_head_cached() {
        return Err(tr("git-undo-root-empty"));
    }
    if controller.has_head_parent_cached() {
        return Err(tr("git-undo-root-has-parent"));
    }
    controller.spawn_commit_git_op(
        vec!["update-ref".to_owned(), "-d".to_owned(), "HEAD".to_owned()],
        tr("git-undo-root-label"),
        tr("git-undo-root-done"),
    )?;
    drop(controller);
    state.shell.notice = Some(tr("git-undo-root-bg"));
    Ok(())
}

/// Executes each non-skipped Push Preview plan (or pushes HEAD OID when preview list is empty).
pub(super) fn confirm_push_preview(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.push_preview_open = false;
    let previews = state.shell.outgoing_push_previews.clone();
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    if previews.is_empty() {
        let outcome = controller.push_head_oid()?;
        drop(controller);
        refresh_undo_snapshot(state);
        return match outcome {
            PushOutcome::Pushed { oid, branch, .. } => {
                state.shell.pending_push_retry = None;
                let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
                state.shell.notice = Some(tr_args(
                    "git-push-done",
                    &[("short", ArgValue::Str(short)), ("branch", ArgValue::Str(&branch))],
                ));
                Ok(())
            }
            PushOutcome::Rejected { reason, .. } => Err(tr_args("git-push-rejected", &[("reason", ArgValue::Str(&reason))])),
            PushOutcome::Failed { reason, .. } => Err(tr_args("git-push-failed", &[("reason", ArgValue::Str(&reason))])),
            _ => Err(tr("git-push-unknown")),
        };
    }
    let mut pushed_count = 0_usize;
    for preview in &previews {
        match plan_push_execution(preview) {
            PushExecutionPlan::Skip => {}
            PushExecutionPlan::BlockedDiverged => {
                return Err(tr_args(
                    "git-push-blocked-diverged",
                    &[
                        ("repo", ArgValue::Str(&preview.label)),
                        ("branch", ArgValue::Str(&preview.local_branch)),
                    ],
                ));
            }
            PushExecutionPlan::Push {
                remote,
                refspec,
                set_upstream,
                force_with_lease,
            } => {
                let mut args = vec!["push".to_owned()];
                if set_upstream {
                    args.push("-u".to_owned());
                }
                if force_with_lease {
                    args.push("--force-with-lease".to_owned());
                }
                args.push(remote.clone());
                args.push(refspec.clone());
                let count = preview.commits.len();
                controller.spawn_commit_git_op(
                    args,
                    tr_args("git-push-repo-label", &[("label", ArgValue::Str(&preview.label))]),
                    tr_args(
                        "git-push-repo-done",
                        &[
                            ("count", ArgValue::Int(count as i64)),
                            ("label", ArgValue::Str(&preview.label)),
                        ],
                    ),
                )?;
                pushed_count += count;
            }
        }
    }
    drop(controller);
    state.shell.notice = Some(tr_args("git-push-bg", &[("count", ArgValue::Int(pushed_count as i64))]));
    Ok(())
}

/// Validates and appends a relative path to `<worktree_dir>/.gitignore` with deduplication.
pub(super) fn append_to_gitignore(
    state: &mut WorkbenchState,
    path_id: u64,
) -> Result<(), String> {
    let raw_path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    let Some(rel_path) = raw_path else {
        return Ok(());
    };
    let normalized = rel_path.replace('\\', "/").trim().to_owned();
    if normalized.is_empty()
        || normalized.starts_with('/')
        || normalized.split('/').any(|seg| seg == "..")
    {
        return Err(tr_args("git-gitignore-invalid", &[("path", ArgValue::Str(&rel_path))]));
    }
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let added = controller.append_to_gitignore_file(&normalized)?;
    controller.refresh_git_state();
    drop(controller);
    refresh_undo_snapshot(state);
    state.shell.notice = Some(if added {
        tr_args("git-gitignore-added", &[("path", ArgValue::Str(&normalized))])
    } else {
        tr_args("git-gitignore-exists", &[("path", ArgValue::Str(&normalized))])
    });
    Ok(())
}

/// Opens the discard/rollback confirmation banner for a specific interned file path.
pub(super) fn request_discard_path(
    state: &mut WorkbenchState,
    path_id: u64,
) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = super::menus::CommitMenuKind::None;
    let path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    if let Some(rel_path) = path {
        state.shell.commit_drawers.tree_nav.select_path(&rel_path);
        state.shell.commit_drawers.pending_discard_path = Some(rel_path);
    }
    Ok(())
}

/// Loads live Git status entries for the active sub-repository (fallback workspace root).
fn load_live_commit_entries(state: &WorkbenchState) -> Vec<kode_git::ChangeTreeEntry> {
    let Ok(root) = active_repo_root(state) else {
        return Vec::new();
    };
    kode_git::GitCliRepo::open(&root)
        .ok()
        .and_then(|repo| repo.status().ok())
        .map(|snap| kode_git::build_change_entries(snap.entries()))
        .unwrap_or_default()
}

/// Opens the discard/rollback confirmation banner for the selected (or first non-conflict) file.
pub(super) fn rollback_selected_file(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = super::menus::CommitMenuKind::None;
    let selected = state
        .shell
        .commit_drawers
        .tree_nav
        .selected_path()
        .map(str::to_owned);
    let entries = load_live_commit_entries(state);
    let target = selected
        .filter(|path| {
            entries
                .iter()
                .any(|e| e.path() == path && e.stage_state() != kode_git::StageCheckState::Conflict)
        })
        .or_else(|| {
            entries
                .iter()
                .find(|e| e.stage_state() != kode_git::StageCheckState::Conflict)
                .map(|e| e.path().to_owned())
        });
    if let Some(path) = target {
        state.shell.commit_drawers.tree_nav.select_path(&path);
        state.shell.commit_drawers.pending_discard_path = Some(path);
    }
    Ok(())
}

/// Opens the Diff viewer for the currently selected file (or the first changed entry).
pub(super) fn open_selected_file_diff(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = super::menus::CommitMenuKind::None;
    let selected = state
        .shell
        .commit_drawers
        .tree_nav
        .selected_path()
        .map(str::to_owned);
    let entries = load_live_commit_entries(state);
    let target = selected
        .filter(|path| entries.iter().any(|e| e.path() == path))
        .or_else(|| entries.first().map(|e| e.path().to_owned()));
    if let Some(rel_path) = target {
        let entry_state = entries
            .iter()
            .find(|e| e.path() == rel_path)
            .map(kode_git::ChangeTreeEntry::stage_state);
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let mode = preferred_diff_mode_for_entry(
            entry_state.or_else(|| controller.stage_state_for(&rel_path)),
        );
        controller.git_log_mut().open_diff_path(&rel_path, mode)?;
        controller.sync_diff_active();
        drop(controller);
        state.shell.commit_drawers.tree_nav.select_path(&rel_path);
    }
    Ok(())
}

/// Independently toggles staging for either `Changes` (`unversioned = false`) or `Unversioned Files`.
///
/// Partially staged and conflicted files are preserved untouched so bulk bucket clicks never
/// clobber fine-grained hunk staging.
pub(super) fn toggle_stage_bucket(
    state: &mut WorkbenchState,
    unversioned: bool,
) -> Result<(), String> {
    let entries = load_live_commit_entries(state);
    let bucket: Vec<(String, kode_git::StageCheckState)> = entries
        .iter()
        .filter(|entry| entry.is_untracked() == unversioned)
        .map(|entry| (entry.path().to_owned(), entry.stage_state()))
        .collect();
    if bucket.is_empty() {
        return Ok(());
    }
    let has_unstaged = bucket
        .iter()
        .any(|(_, s)| *s == kode_git::StageCheckState::Unstaged);
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    if has_unstaged {
        for (path, st) in bucket {
            if st == kode_git::StageCheckState::Unstaged {
                controller.stage_file_disk(&path)?;
            }
        }
    } else {
        for (path, st) in bucket {
            if st == kode_git::StageCheckState::FullyStaged {
                controller.unstage_file(&path)?;
            }
        }
    }
    Ok(())
}

