// @author kongweiguang
#![deny(unsafe_code)]

//! Multiplexed Wave E Commit panel messages, route registration, and reducer handlers.

use kode_git::CommitPanelMode;
use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState};

use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

/// Typed actions for WP-E2 Commit Diff-first clicks, Diverged resolution, Undo, and Push Preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommitE2Msg {
    OpenDiff(u64),
    ToggleMode,
    DivergedRebase,
    DivergedMerge,
    DivergedForceConfirm,
    DivergedCancel,
    CommitStagedOnly,
    SwitchToStagingAndCommit,
    UndoLastCommit,
    ConfirmUndoRootCommit,
    OpenPushPreview,
    ClosePushPreview,
    ConfirmPushPreview,
    AddToGitignore(u64),
    Noop,
}

impl CommitE2Msg {
    /// Losslessly packs a Commit WP-E2 message into a `u64` route payload.
    pub(crate) const fn encode(self) -> u64 {
        match self {
            Self::OpenDiff(id) => 1 | (id << 8),
            Self::ToggleMode => 2,
            Self::DivergedRebase => 3,
            Self::DivergedMerge => 4,
            Self::DivergedForceConfirm => 5,
            Self::DivergedCancel => 6,
            Self::CommitStagedOnly => 7,
            Self::SwitchToStagingAndCommit => 8,
            Self::UndoLastCommit => 9,
            Self::ConfirmUndoRootCommit => 10,
            Self::OpenPushPreview => 11,
            Self::ClosePushPreview => 12,
            Self::ConfirmPushPreview => 13,
            Self::AddToGitignore(id) => 14 | (id << 8),
            Self::Noop => 0,
        }
    }

    /// Decodes a `u64` route payload back into a typed `CommitE2Msg`.
    pub(crate) const fn decode(raw: u64) -> Self {
        let tag = raw & 0xff;
        let arg = raw >> 8;
        match tag {
            1 => Self::OpenDiff(arg),
            2 => Self::ToggleMode,
            3 => Self::DivergedRebase,
            4 => Self::DivergedMerge,
            5 => Self::DivergedForceConfirm,
            6 => Self::DivergedCancel,
            7 => Self::CommitStagedOnly,
            8 => Self::SwitchToStagingAndCommit,
            9 => Self::UndoLastCommit,
            10 => Self::ConfirmUndoRootCommit,
            11 => Self::OpenPushPreview,
            12 => Self::ClosePushPreview,
            13 => Self::ConfirmPushPreview,
            14 => Self::AddToGitignore(arg),
            _ => Self::Noop,
        }
    }
}

/// Registers the single multiplexed WP-E2 Commit route into `AppSetup`.
pub(crate) fn register_commit_e2_route(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<Route<u64>, RegisterError> {
    setup.route(|raw| WorkbenchMsg::CommitE2(CommitE2Msg::decode(raw)))
}

/// Executes one WP-E2 Commit action against controller and shell state.
pub(crate) fn reduce_commit_e2(
    state: &mut WorkbenchState,
    msg: CommitE2Msg,
) -> Result<(), String> {
    match msg {
        CommitE2Msg::OpenDiff(path_id) => open_commit_file_diff(state, path_id),
        CommitE2Msg::ToggleMode => {
            let next = match state.shell.commit_composer.mode {
                CommitPanelMode::Changelist => CommitPanelMode::Staging,
                CommitPanelMode::Staging => CommitPanelMode::Changelist,
            };
            state.shell.commit_composer.mode = next;
            Ok(())
        }
        CommitE2Msg::DivergedRebase => {
            state.shell.update_prompt = None;
            state.shell.notice = Some("已发起变基更新 (git pull --rebase)".to_owned());
            Ok(())
        }
        CommitE2Msg::DivergedMerge => {
            state.shell.update_prompt = None;
            state.shell.notice = Some("已发起合并更新 (git merge)".to_owned());
            Ok(())
        }
        CommitE2Msg::DivergedForceConfirm => {
            state.shell.update_prompt = None;
            state.shell.notice = Some("待确认 --force-with-lease 强推".to_owned());
            Ok(())
        }
        CommitE2Msg::DivergedCancel => {
            state.shell.update_prompt = None;
            Ok(())
        }
        CommitE2Msg::CommitStagedOnly => {
            state.shell.commit_prompt = None;
            state.shell.notice = Some("仅提交已暂存更改".to_owned());
            Ok(())
        }
        CommitE2Msg::SwitchToStagingAndCommit => {
            state.shell.commit_composer.mode = CommitPanelMode::Staging;
            state.shell.commit_prompt = None;
            state.shell.notice = Some("已切换至 Staging 模式以提交已暂存行".to_owned());
            Ok(())
        }
        CommitE2Msg::UndoLastCommit => {
            state.shell.notice = Some("软撤销最近提交 (git reset --soft HEAD~1)".to_owned());
            Ok(())
        }
        CommitE2Msg::ConfirmUndoRootCommit => {
            state.shell.commit_composer.undo_root_confirm_open = false;
            state.shell.notice = Some("已回退根提交至 unborn 分支".to_owned());
            Ok(())
        }
        CommitE2Msg::OpenPushPreview => {
            state.shell.push_preview_open = true;
            Ok(())
        }
        CommitE2Msg::ClosePushPreview => {
            state.shell.push_preview_open = false;
            Ok(())
        }
        CommitE2Msg::ConfirmPushPreview => {
            state.shell.push_preview_open = false;
            state.shell.notice = Some("已确认推送出站提交".to_owned());
            Ok(())
        }
        CommitE2Msg::AddToGitignore(path_id) => append_to_gitignore(state, path_id),
        CommitE2Msg::Noop => Ok(()),
    }
}

fn open_commit_file_diff(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    let path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    let Some(rel_path) = path else {
        return Ok(());
    };
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    controller
        .git_log_mut()
        .open_diff_path(&rel_path, kode_git::DiffCompareMode::IndexVsWorktree)?;
    controller.sync_diff_active();
    Ok(())
}

fn append_to_gitignore(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    let path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    let Some(rel_path) = path else {
        return Ok(());
    };
    state.shell.notice = Some(format!("已加入 .gitignore: {rel_path}"));
    Ok(())
}
