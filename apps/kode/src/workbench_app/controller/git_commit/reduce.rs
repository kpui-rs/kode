// @author kongweiguang

//! Reducer wiring for Commit panel tri-state staging, push retries, updates, and branch popup.

use std::time::Instant;

use kode_core::i18n::ArgValue;
use kode_git::{PushOutcome, StageCheckState};

use super::CommitPushMode;
use crate::workbench_app::emit::project::commit::actions_ops::record_stage_console;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{CommitActionPrompt, PanelId, PendingPushRetry};

/// Applies WP-G2 Commit panel and Branch popup messages cleanly.
pub(crate) fn reduce_git_commit_message(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::ToggleStageFile(id) => { let r = handle_toggle_stage_file(state, id); sync_multi_after(state, r) }
        WorkbenchMsg::ToggleStageFolder(id) => { let r = handle_toggle_stage_folder(state, id); sync_multi_after(state, r) }
        WorkbenchMsg::ToggleCommitFolder(id) => handle_toggle_commit_folder(state, id),
        WorkbenchMsg::CheckoutBranch(id) => super::branch_ops::reduce_checkout_branch(state, id),
        WorkbenchMsg::CommitSelected => run_commit(state, CommitPushMode::CommitOnly),
        WorkbenchMsg::CommitAndPush => {
            if state.shell.push_preview_open && state.shell.branch_flow.push_plan.is_some() {
                super::branch_ops::reduce_push_current(state)
            } else {
                run_commit(state, CommitPushMode::CommitAndPush)
            }
        }
        WorkbenchMsg::RetryPendingPush => {
            if super::branch_ops::retry_branch_operation(state)? {
                Ok(())
            } else {
                run_retry_push(state)
            }
        }
        WorkbenchMsg::ToggleAmend => { super::quick_ops::toggle_amend(state); Ok(()) }
        WorkbenchMsg::CommitExpandAll => { state.shell.commit_collapsed_folders.clear(); Ok(()) }
        WorkbenchMsg::CommitCollapseAll => {
            let folders: Vec<String> = state.controller.try_borrow().map_err(|_| "workbench controller is already borrowed".to_owned())?.git.folder_summaries().keys().filter(|k| !k.is_empty()).cloned().collect();
            state.shell.commit_collapsed_folders.extend(folders);
            Ok(())
        }
        WorkbenchMsg::CommitRefresh => {
            let res = state.controller.try_borrow_mut().map_err(|_| "workbench controller is already borrowed".to_owned()).map(|mut c| c.refresh_git_state());
            let synced = sync_multi_after(state, res);
            crate::workbench_app::emit::project::commit::actions::refresh_undo_snapshot(state);
            synced
        }
        WorkbenchMsg::PromptStageRemaining => apply_commit_prompt(state, PromptOp::StageRemaining),
        WorkbenchMsg::PromptUnstageAll => apply_commit_prompt(state, PromptOp::UnstageAll),
        WorkbenchMsg::PromptViewHunk => apply_commit_prompt(state, PromptOp::ViewHunk),
        WorkbenchMsg::PromptSaveAndStage => apply_commit_prompt(state, PromptOp::SaveAndStage),
        WorkbenchMsg::PromptStageDiskOnly => {
            if super::branch_ops::consume_stash_switch_choice(state)? { Ok(()) } else { apply_commit_prompt(state, PromptOp::StageDiskOnly) }
        }
        WorkbenchMsg::DismissCommitPrompt => {
            if !super::branch_ops::dismiss_branch_error(state) { state.shell.commit_prompt = None; }
            Ok(())
        }
        WorkbenchMsg::DismissPushBanner => { state.shell.pending_push_retry = None; Ok(()) }
        WorkbenchMsg::DismissUpdatePrompt => { state.shell.update_prompt = None; Ok(()) }
        other => reduce_branch_message(state, other),
    }
}

/// Immediately mirrors active-repo staging state into `git_multi` so checkboxes stay live.
fn sync_multi_after(state: &mut WorkbenchState, result: Result<(), String>) -> Result<(), String> {
    let _ = crate::workbench_app::controller::git_multi_repo::sync_git_multi_ui(state);
    result
}

/// Applies branch popup, update, and push commands cleanly outside the commit match.
fn reduce_branch_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::UpdateProject => super::branch_ops::reduce_update_project(state),
        WorkbenchMsg::PushCurrentBranch => super::branch_ops::reduce_push_current(state),
        WorkbenchMsg::FocusBranchFilter => super::branch_ops::reduce_focus_branch_filter(state),
        WorkbenchMsg::ToggleNewBranchInput => {
            super::branch_ops::reduce_toggle_new_branch_input(state)
        }
        WorkbenchMsg::ToggleNewBranchCheckout => {
            super::branch_ops::reduce_toggle_new_branch_checkout(state)
        }
        WorkbenchMsg::ConfirmNewBranch => super::branch_ops::reduce_confirm_new_branch(state),
        WorkbenchMsg::CancelNewBranch => super::branch_ops::reduce_cancel_new_branch(state),
        _ => Ok(()),
    }
}

enum PromptOp {
    StageRemaining,
    UnstageAll,
    ViewHunk,
    SaveAndStage,
    StageDiskOnly,
}

fn resolve_path(state: &WorkbenchState, id: u64) -> Result<String, String> {
    state
        .paths
        .try_borrow()
        .map_err(|_| "path interner is already borrowed".to_owned())?
        .get(id)
        .map(str::to_owned)
        .ok_or_else(|| "selected path is no longer available".to_owned())
}

fn handle_toggle_stage_file(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    if matches!(
        state.shell.commit_drawers.active_menu,
        crate::workbench_app::emit::project::commit::menus::CommitMenuKind::Row { .. }
    ) {
        state.shell.commit_drawers.active_menu =
            crate::workbench_app::emit::project::commit::menus::CommitMenuKind::None;
    }
    let path = resolve_path(state, id)?;
    let (stage_state, is_dirty) = {
        let controller = state
            .controller
            .try_borrow()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        (
            controller.stage_state_for(&path),
            controller.is_open_file_dirty(&path),
        )
    };
    match stage_state {
        Some(StageCheckState::Conflict) => {
            state.shell.notice = Some(tr_args(
                "git-stage-conflict",
                &[("path", ArgValue::Str(&path))],
            ));
            Ok(())
        }
        Some(StageCheckState::PartiallyStaged) => {
            state.shell.commit_prompt = Some(CommitActionPrompt::PartiallyStaged { path });
            Ok(())
        }
        Some(StageCheckState::FullyStaged) => {
            state.shell.commit_prompt = None;
            let started = Instant::now();
            let mut controller = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?;
            let root = controller.active_git_repo_root();
            let res = controller.unstage_file(&path);
            let label = format!("git reset HEAD -- {path}");
            record_stage_console(&mut controller, Some(&root), &label, started, &res);
            res
        }
        Some(StageCheckState::Unstaged) | None => {
            if is_dirty {
                state.shell.commit_prompt = Some(CommitActionPrompt::DirtyOpenFile { path });
                Ok(())
            } else {
                state.shell.commit_prompt = None;
                let started = Instant::now();
                let mut controller = state
                    .controller
                    .try_borrow_mut()
                    .map_err(|_| "workbench controller is already borrowed".to_owned())?;
                let root = controller.active_git_repo_root();
                let res = controller.stage_file_disk(&path);
                let label = format!("git add -- {path}");
                record_stage_console(&mut controller, Some(&root), &label, started, &res);
                res
            }
        }
        _ => Ok(()),
    }
}

fn handle_toggle_stage_folder(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    let folder = resolve_path(state, id)?;
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{}/", folder.trim_end_matches('/'))
    };
    let (has_conflict, partial_path, dirty_path, fully_staged) = {
        let controller = state
            .controller
            .try_borrow()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let fully_staged = controller
            .git
            .folder_summaries()
            .get(&folder)
            .copied()
            .map(kode_git::FolderStateSummary::state)
            == Some(StageCheckState::FullyStaged);
        let mut has_conflict = None;
        let mut partial_path = None;
        let mut dirty_path = None;
        for entry in controller.git.commit_entries() {
            let path = entry.path();
            if !prefix.is_empty() && !path.starts_with(&prefix) {
                continue;
            }
            if !fully_staged {
                if entry.stage_state() == StageCheckState::Conflict && has_conflict.is_none() {
                    has_conflict = Some(path.to_owned());
                } else if entry.stage_state() == StageCheckState::PartiallyStaged
                    && partial_path.is_none()
                {
                    partial_path = Some(path.to_owned());
                } else if entry.stage_state() == StageCheckState::Unstaged
                    && controller.is_open_file_dirty(path)
                    && dirty_path.is_none()
                {
                    dirty_path = Some(path.to_owned());
                }
            }
        }
        (has_conflict, partial_path, dirty_path, fully_staged)
    };
    if !fully_staged {
        if let Some(path) = has_conflict {
            state.shell.commit_prompt = None;
            state.shell.notice = Some(tr_args(
                "git-stage-folder-conflict",
                &[("path", ArgValue::Str(&path))],
            ));
            return Ok(());
        }
        if let Some(path) = partial_path {
            state.shell.commit_prompt = Some(CommitActionPrompt::PartiallyStaged { path });
            return Ok(());
        }
        if let Some(path) = dirty_path {
            state.shell.commit_prompt = Some(CommitActionPrompt::DirtyOpenFile { path });
            return Ok(());
        }
    }
    state.shell.commit_prompt = None;
    let started = Instant::now();
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let root = controller.active_git_repo_root();
    let res = controller.toggle_stage_folder(&folder);
    let prefix = if fully_staged { "git reset HEAD --" } else { "git add --" };
    let label = format!("{prefix} {folder}");
    record_stage_console(&mut controller, Some(&root), &label, started, &res);
    res
}

fn handle_toggle_commit_folder(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    let folder = resolve_path(state, id)?;
    if !state.shell.commit_collapsed_folders.remove(&folder) {
        state.shell.commit_collapsed_folders.insert(folder);
    }
    Ok(())
}

fn apply_commit_prompt(state: &mut WorkbenchState, op: PromptOp) -> Result<(), String> {
    let Some(prompt) = state.shell.commit_prompt.take() else {
        return Ok(());
    };
    let path = match prompt {
        CommitActionPrompt::PartiallyStaged { path }
        | CommitActionPrompt::DirtyOpenFile { path } => path,
    };
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    match op {
        PromptOp::StageRemaining | PromptOp::StageDiskOnly => controller.stage_file_disk(&path),
        PromptOp::UnstageAll => controller.unstage_file(&path),
        PromptOp::SaveAndStage => controller.save_and_stage_file(&path),
        PromptOp::ViewHunk => {
            controller
                .git_log_mut()
                .open_diff_path(&path, kode_git::DiffCompareMode::IndexVsWorktree)?;
            controller.sync_diff_active();
            drop(controller);
            state.shell.activate_panel(PanelId::Git);
            Ok(())
        }
    }
}

fn run_commit(state: &mut WorkbenchState, push_mode: CommitPushMode) -> Result<(), String> {
    if super::branch_ops::consume_commit_first_choice(state)? {
        return Ok(());
    }
    let composer_text = state.shell.commit_composer.text();
    let message = if !composer_text.is_empty() {
        composer_text.to_owned()
    } else {
        state.shell.commit_message.clone()
    };
    let amend = state.shell.commit_composer.amend || state.shell.commit_amend;
    let opts = super::pre_commit::PreCommitOptions {
        trim_trailing_ws: state.shell.commit_composer.reformat_changed,
        ensure_final_newline: state.shell.commit_composer.ensure_final_newline,
    };
    let mut checks_notice = None;
    if !message.trim().is_empty() && opts.any_enabled() {
        let root = state
            .controller
            .try_borrow()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?
            .active_git_repo_root();
        let summary = super::pre_commit::apply_pre_commit_checks(&root, opts)?;
        if summary.modified_files > 0 {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.refresh_git_state();
            }
            checks_notice = Some(super::pre_commit::format_pre_commit_notice(&summary));
        }
    }
    // Kick off the full verified commit on a worker so the UI thread never blocks on Git.
    state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .begin_commit_async(message, amend, push_mode)?;
    state.shell.notice = Some(checks_notice.unwrap_or_else(|| tr("git-committing")));
    Ok(())
}

fn run_retry_push(state: &mut WorkbenchState) -> Result<(), String> {
    let Some(pending) = state.shell.pending_push_retry.clone() else {
        return Ok(());
    };
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .retry_push_oid(&pending.oid, &pending.remote, &pending.branch)?;
    record_push_outcome(state, outcome);
    Ok(())
}

fn record_push_outcome(state: &mut WorkbenchState, outcome: PushOutcome) {
    match outcome {
        PushOutcome::Pushed { oid, branch, .. } => {
            state.shell.pending_push_retry = None;
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.notice = Some(tr_args(
                "git-pushed-ref",
                &[
                    ("short", ArgValue::Str(short)),
                    ("branch", ArgValue::Str(&branch)),
                ],
            ));
        }
        PushOutcome::Rejected {
            oid,
            remote,
            branch,
            reason,
        } => {
            state.shell.pending_push_retry = Some(PendingPushRetry {
                oid: oid.as_str().to_owned(),
                remote,
                branch,
                reason: reason.clone(),
                rejected: true,
            });
            state.shell.notice = Some(tr_args(
                "git-push-rejected-no-force",
                &[("reason", ArgValue::Str(&reason))],
            ));
        }
        PushOutcome::Failed {
            oid,
            remote,
            branch,
            reason,
        } => {
            state.shell.pending_push_retry = Some(PendingPushRetry {
                oid: oid.as_str().to_owned(),
                remote,
                branch,
                reason: reason.clone(),
                rejected: false,
            });
            state.shell.notice = Some(tr_args(
                "git-push-failed",
                &[("reason", ArgValue::Str(&reason))],
            ));
        }
        _ => {}
    }
}
