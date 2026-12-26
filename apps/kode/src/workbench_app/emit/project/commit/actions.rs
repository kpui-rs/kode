// @author kongweiguang
#![deny(unsafe_code)]

//! Multiplexed Wave E Commit panel messages, route registration, and reducer dispatch.

use kode_git::CommitPanelMode;
use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState};

pub(crate) use super::actions_ops::refresh_undo_snapshot;
use super::actions_ops::{
    append_to_gitignore, commit_staged_only, confirm_push_preview, confirm_undo_root_commit,
    open_commit_file_diff, run_diverged_git_action, run_force_with_lease_push, undo_last_commit,
};
use crate::workbench_app::i18n::tr;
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
    ToggleStashesDrawer,
    ToggleWorktreesDrawer,
    ToggleRecentDrawer,
    StashSave,
    StashPop,
    FileHistory,
    ToggleBlame,
    CherryPickLatest,
    RevertLatest,
    CompareBranches,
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
            Self::ToggleStashesDrawer => 15,
            Self::ToggleWorktreesDrawer => 16,
            Self::ToggleRecentDrawer => 17,
            Self::StashSave => 18,
            Self::StashPop => 19,
            Self::FileHistory => 20,
            Self::ToggleBlame => 21,
            Self::CherryPickLatest => 22,
            Self::RevertLatest => 23,
            Self::CompareBranches => 24,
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
            15 => Self::ToggleStashesDrawer,
            16 => Self::ToggleWorktreesDrawer,
            17 => Self::ToggleRecentDrawer,
            18 => Self::StashSave,
            19 => Self::StashPop,
            20 => Self::FileHistory,
            21 => Self::ToggleBlame,
            22 => Self::CherryPickLatest,
            23 => Self::RevertLatest,
            24 => Self::CompareBranches,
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

/// Dispatches one WP-E2 Commit action to real repository and controller executors.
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
        CommitE2Msg::DivergedRebase => run_diverged_git_action(
            state,
            &["pull", "--rebase"],
            &tr("git-diverged-rebase-label"),
            &tr("git-diverged-rebase-done"),
        ),
        CommitE2Msg::DivergedMerge => run_diverged_git_action(
            state,
            &["pull", "--no-rebase"],
            &tr("git-diverged-merge-label"),
            &tr("git-diverged-merge-done"),
        ),
        CommitE2Msg::DivergedForceConfirm => run_force_with_lease_push(state),
        CommitE2Msg::DivergedCancel => {
            state.shell.update_prompt = None;
            Ok(())
        }
        CommitE2Msg::CommitStagedOnly => commit_staged_only(state),
        CommitE2Msg::SwitchToStagingAndCommit => {
            state.shell.commit_composer.mode = CommitPanelMode::Staging;
            state.shell.commit_prompt = None;
            state.shell.notice = Some(tr("git-staging-mode-notice"));
            Ok(())
        }
        CommitE2Msg::UndoLastCommit => undo_last_commit(state),
        CommitE2Msg::ConfirmUndoRootCommit => confirm_undo_root_commit(state),
        CommitE2Msg::OpenPushPreview => {
            state.shell.push_preview_open = true;
            Ok(())
        }
        CommitE2Msg::ClosePushPreview => {
            state.shell.push_preview_open = false;
            Ok(())
        }
        CommitE2Msg::ConfirmPushPreview => confirm_push_preview(state),
        CommitE2Msg::AddToGitignore(path_id) => append_to_gitignore(state, path_id),
        CommitE2Msg::ToggleStashesDrawer => {
            state.shell.commit_drawers.stashes_open = !state.shell.commit_drawers.stashes_open;
            if state.shell.commit_drawers.stashes_open { super::stash_history::refresh_stash_entries(state); }
            Ok(())
        }
        CommitE2Msg::ToggleWorktreesDrawer => { state.shell.commit_drawers.worktrees_open = !state.shell.commit_drawers.worktrees_open; Ok(()) }
        CommitE2Msg::ToggleRecentDrawer => {
            state.shell.commit_drawers.recent_open = !state.shell.commit_drawers.recent_open;
            if state.shell.commit_drawers.recent_open && state.shell.commit_drawers.file_history_entries.is_empty() {
                let _ = super::stash_history::load_active_file_history(state);
            }
            Ok(())
        }
        CommitE2Msg::StashSave => super::stash_history::save_current_stash(state),
        CommitE2Msg::StashPop => super::stash_history::pop_latest_stash(state),
        CommitE2Msg::FileHistory => super::stash_history::load_active_file_history(state),
        CommitE2Msg::ToggleBlame => {
            state.shell.w6.blame_visible = !state.shell.w6.blame_visible;
            if state.shell.w6.blame_visible {
                crate::workbench_app::emit::editor::gutter_diff::request_blame_async(state, None);
            }
            Ok(())
        }
        CommitE2Msg::CherryPickLatest => super::stash_history::cherry_pick_latest_history(state),
        CommitE2Msg::RevertLatest => super::stash_history::revert_latest_history(state),
        CommitE2Msg::CompareBranches => super::stash_history::compare_head_with_default(state),
        CommitE2Msg::Noop => Ok(()),
    }
}
