// @author kongweiguang

//! Reducer wiring for Commit panel tri-state staging, push retries, updates, and branch popup.

use kode_core::i18n::ArgValue;
use kode_git::{PushOutcome, StageCheckState, UpdateOutcome};

use super::{CommitExecution, CommitPushMode};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{
    ActiveInput, CommitActionPrompt, PanelId, PendingPushRetry, PopupKind, UpdatePromptState,
};

/// Applies WP-G2 Commit panel and Branch popup messages cleanly.
pub(crate) fn reduce_git_commit_message(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::ToggleStageFile(id) => handle_toggle_stage_file(state, id),
        WorkbenchMsg::ToggleStageFolder(id) => handle_toggle_stage_folder(state, id),
        WorkbenchMsg::ToggleCommitFolder(id) => handle_toggle_commit_folder(state, id),
        WorkbenchMsg::CheckoutBranch(id) => handle_checkout_branch(state, id),
        WorkbenchMsg::CommitSelected => run_commit(state, CommitPushMode::CommitOnly),
        WorkbenchMsg::CommitAndPush => run_commit(state, CommitPushMode::CommitAndPush),
        WorkbenchMsg::RetryPendingPush => run_retry_push(state),
        WorkbenchMsg::ToggleAmend => {
            super::quick_ops::toggle_amend(state);
            Ok(())
        }
        WorkbenchMsg::CommitExpandAll => {
            state.shell.commit_collapsed_folders.clear();
            Ok(())
        }
        WorkbenchMsg::CommitCollapseAll => {
            let folders: Vec<String> = state
                .controller
                .try_borrow()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?
                .git
                .folder_summaries()
                .keys()
                .filter(|key| !key.is_empty())
                .cloned()
                .collect();
            state.shell.commit_collapsed_folders.extend(folders);
            Ok(())
        }
        WorkbenchMsg::CommitRefresh => {
            state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?
                .refresh_git_state();
            crate::workbench_app::emit::project::commit::actions::refresh_undo_snapshot(state);
            Ok(())
        }
        WorkbenchMsg::PromptStageRemaining => apply_commit_prompt(state, PromptOp::StageRemaining),
        WorkbenchMsg::PromptUnstageAll => apply_commit_prompt(state, PromptOp::UnstageAll),
        WorkbenchMsg::PromptViewHunk => apply_commit_prompt(state, PromptOp::ViewHunk),
        WorkbenchMsg::PromptSaveAndStage => apply_commit_prompt(state, PromptOp::SaveAndStage),
        WorkbenchMsg::PromptStageDiskOnly => apply_commit_prompt(state, PromptOp::StageDiskOnly),
        WorkbenchMsg::DismissCommitPrompt => {
            state.shell.commit_prompt = None;
            Ok(())
        }
        WorkbenchMsg::DismissPushBanner => {
            state.shell.pending_push_retry = None;
            Ok(())
        }
        WorkbenchMsg::DismissUpdatePrompt => {
            state.shell.update_prompt = None;
            Ok(())
        }
        other => reduce_branch_message(state, other),
    }
}

/// Applies branch popup, update, and push commands cleanly outside the commit match.
fn reduce_branch_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::UpdateProject => run_update_project(state),
        WorkbenchMsg::PushCurrentBranch => run_push_head(state),
        WorkbenchMsg::FocusBranchFilter => {
            state.shell.open_popup = Some(PopupKind::Branch);
            state.shell.active_input = ActiveInput::BranchFilter;
            Ok(())
        }
        WorkbenchMsg::ToggleNewBranchInput => {
            state.shell.new_branch_open = !state.shell.new_branch_open;
            state.shell.new_branch_error = None;
            if !state.shell.new_branch_open {
                state.shell.w6.pending_branch_base = None;
            }
            state.shell.active_input = if state.shell.new_branch_open {
                ActiveInput::NewBranch
            } else {
                ActiveInput::BranchFilter
            };
            Ok(())
        }
        WorkbenchMsg::ToggleNewBranchCheckout => {
            state.shell.new_branch_checkout = !state.shell.new_branch_checkout;
            Ok(())
        }
        WorkbenchMsg::ConfirmNewBranch => run_create_branch(state),
        WorkbenchMsg::CancelNewBranch => {
            state.shell.new_branch_open = false;
            state.shell.new_branch_error = None;
            state.shell.w6.pending_branch_base = None;
            state.shell.active_input = ActiveInput::BranchFilter;
            Ok(())
        }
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
            state.shell.notice = Some(tr_args("git-stage-conflict", &[("path", ArgValue::Str(&path))]));
            Ok(())
        }
        Some(StageCheckState::PartiallyStaged) => {
            state.shell.commit_prompt = Some(CommitActionPrompt::PartiallyStaged { path });
            Ok(())
        }
        Some(StageCheckState::FullyStaged) => {
            state.shell.commit_prompt = None;
            state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?
                .unstage_file(&path)
        }
        Some(StageCheckState::Unstaged) | None => {
            if is_dirty {
                state.shell.commit_prompt = Some(CommitActionPrompt::DirtyOpenFile { path });
                Ok(())
            } else {
                state.shell.commit_prompt = None;
                state
                    .controller
                    .try_borrow_mut()
                    .map_err(|_| "workbench controller is already borrowed".to_owned())?
                    .stage_file_disk(&path)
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
            state.shell.notice = Some(tr_args("git-stage-folder-conflict", &[("path", ArgValue::Str(&path))]));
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
    state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .toggle_stage_folder(&folder)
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
    let composer_text = state.shell.commit_composer.text();
    let message = if !composer_text.is_empty() {
        composer_text.to_owned()
    } else {
        state.shell.commit_message.clone()
    };
    let amend = state.shell.commit_composer.amend || state.shell.commit_amend;
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .commit_and_optionally_push(&message, amend, push_mode)?;
    match outcome {
        CommitExecution::Committed { oid, pushed } => {
            state.shell.commit_composer.clear_after_commit(&message);
            state.shell.commit_message.clear();
            state.shell.commit_amend = false;
            state.amend_draft = super::quick_ops::AmendDraftState::default();
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = None;
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.notice = Some(if pushed {
                tr_args("git-committed-and-pushed", &[("short", ArgValue::Str(short))])
            } else {
                tr_args("git-committed", &[("short", ArgValue::Str(short))])
            });
        }
        CommitExecution::HookModified { oid, warning } => {
            state.shell.commit_composer.clear_after_commit(&message);
            state.shell.commit_message.clear();
            state.shell.commit_amend = false;
            state.amend_draft = super::quick_ops::AmendDraftState::default();
            state.shell.pending_push_retry = None;
            state.shell.commit_warning = Some(warning);
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.notice = Some(tr_args("git-committed-hook", &[("short", ArgValue::Str(short))]));
        }
        CommitExecution::CommittedPushPending {
            oid,
            remote,
            branch,
            reason,
            rejected,
        } => {
            state.shell.commit_composer.clear_after_commit(&message);
            state.shell.commit_message.clear();
            state.shell.commit_amend = false;
            state.amend_draft = super::quick_ops::AmendDraftState::default();
            state.shell.commit_warning = None;
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.pending_push_retry = Some(PendingPushRetry {
                oid: oid.as_str().to_owned(),
                remote,
                branch,
                reason: reason.clone(),
                rejected,
            });
            state.shell.notice = Some(tr_args("git-committed-push-failed", &[("short", ArgValue::Str(short)), ("reason", ArgValue::Str(&reason))]));
        }
    }
    crate::workbench_app::emit::project::commit::actions::refresh_undo_snapshot(state);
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

fn run_push_head(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.close_popup();
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .push_head_oid()?;
    record_push_outcome(state, outcome);
    Ok(())
}

fn record_push_outcome(state: &mut WorkbenchState, outcome: PushOutcome) {
    match outcome {
        PushOutcome::Pushed { oid, branch, .. } => {
            state.shell.pending_push_retry = None;
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.notice = Some(tr_args("git-pushed-ref", &[("short", ArgValue::Str(short)), ("branch", ArgValue::Str(&branch))]));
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
            state.shell.notice = Some(tr_args("git-push-rejected-no-force", &[("reason", ArgValue::Str(&reason))]));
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
            state.shell.notice = Some(tr_args("git-push-failed", &[("reason", ArgValue::Str(&reason))]));
        }
        _ => {}
    }
}

fn run_update_project(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.close_popup();
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .update_project_ff_only()?;
    match outcome {
        UpdateOutcome::AlreadyUpToDate => {
            state.shell.update_prompt = None;
            state.shell.notice = Some(tr("git-update-up-to-date"));
        }
        UpdateOutcome::FastForwarded { to, .. } => {
            state.shell.update_prompt = None;
            let short = to.as_str().get(..7).unwrap_or(to.as_str());
            state.shell.notice = Some(tr_args("git-update-ff", &[("short", ArgValue::Str(short))]));
        }
        UpdateOutcome::Diverged { message } => {
            state.shell.update_prompt = Some(UpdatePromptState {
                title: "git-update-diverged-title",
                message: message.clone(),
            });
            state.shell.notice = Some(tr_args("git-update-diverged-notice", &[("message", ArgValue::Str(&message))]));
        }
        UpdateOutcome::NoUpstream { message } => {
            state.shell.update_prompt = Some(UpdatePromptState {
                title: "git-update-no-upstream-title",
                message: message.clone(),
            });
            state.shell.notice = Some(tr_args("git-update-failed", &[("message", ArgValue::Str(&message))]));
        }
        UpdateOutcome::Failed { message } => {
            state.shell.notice = Some(tr_args("git-update-failed", &[("message", ArgValue::Str(&message))]));
        }
        _ => {}
    }
    Ok(())
}

fn run_create_branch(state: &mut WorkbenchState) -> Result<(), String> {
    let name = state.shell.new_branch_name.clone();
    let checkout = state.shell.new_branch_checkout;
    let base_oid = state
        .shell
        .w6
        .pending_branch_base
        .as_ref()
        .map(|(o, _)| o.clone());
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|mut c| c.create_branch_at(&name, base_oid.as_deref(), checkout));
    match outcome {
        Ok(created) => {
            state.shell.new_branch_name.clear();
            state.shell.new_branch_open = false;
            state.shell.new_branch_error = None;
            state.shell.w6.pending_branch_base = None;
            state.shell.close_popup();
            state.shell.notice = Some(if checkout {
                tr_args("git-branch-created-switched", &[("name", ArgValue::Str(&created))])
            } else {
                tr_args("git-branch-created", &[("name", ArgValue::Str(&created))])
            });
        }
        Err(error) => {
            state.shell.new_branch_error = Some(error);
        }
    }
    Ok(())
}

fn handle_checkout_branch(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    let target = resolve_path(state, id)?;
    let res = state.controller.try_borrow_mut().map_err(|_| "workbench controller is already borrowed".to_owned())?.checkout_branch_named(&target);
    state.shell.close_popup();
    state.shell.notice = Some(match res {
        Ok(switched) => tr_args("git-branch-switched", &[("name", ArgValue::Str(&switched))]),
        Err(error) => error,
    });
    Ok(())
}
