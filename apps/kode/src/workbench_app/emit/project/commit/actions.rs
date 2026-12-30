// @author kongweiguang
#![deny(unsafe_code)]

//! Multiplexed Wave E Commit panel messages, route registration, and reducer dispatch.

#[path = "dd14_actions.rs"]
pub(crate) mod dd14_actions;

use kode_git::{CommitPanelMode, MergeConflictAction};
use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState};

pub(crate) use super::actions_ops::refresh_undo_snapshot;
use super::actions_ops::{
    append_to_gitignore, commit_staged_only, confirm_push_preview, confirm_undo_root_commit,
    open_commit_file_diff, open_selected_file_diff, request_discard_path, rollback_selected_file,
    run_diverged_git_action, run_force_with_lease_push, toggle_stage_bucket, undo_last_commit,
};
use super::menus::CommitMenuKind;
use self::dd14_actions::{
    DiffLineOp, apply_diff_selected_lines, apply_stash_at, confirm_discard_file,
    confirm_drop_stash_at, decode_stage_line, merge_apply_resolved, merge_resolve_id,
    merge_undo_id, pop_stash_at, view_stash_diff_at,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

/// Typed actions for WP-E2 Commit Diff-first clicks, Diverged resolution, Undo, Push Preview, and DD-14.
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
    DiscardConfirm(u64),
    DiscardCancel,
    StashApply(u64),
    StashPopAt(u64),
    StashDropPrompt(u64),
    StashDropConfirm(u64),
    StashDropCancel,
    StashDiff(u64),
    MergeAcceptCurrent(u64),
    MergeAcceptIncoming(u64),
    MergeAcceptBoth(u64),
    MergeUndo(u64),
    MergePrevConflict,
    MergeNextConflict,
    MergeAcceptAllCurrent,
    MergeAcceptAllIncoming,
    MergeOpen3Pane,
    MergeApplyResolved,
    DiffToggleLine(u64),
    DiffStageSelectedLines,
    DiffUnstageSelectedLines,
    DiffRevertSelectedLines,
    DiffClearLineSelection,
    CommitTreeSelect(u64),
    BranchRebase(u64),
    ToggleGroupMenu,
    ToggleMoreMenu,
    CloseMenu,
    SetGroupBy(u64),
    OpenRowContextMenu(u64),
    OpenStashContextMenu(u64),
    RequestDiscardPath(u64),
    RollbackSelected,
    OpenSelectedDiff,
    ToggleChangesRoot,
    ToggleUnversionedRoot,
    ToggleStageChangesRoot,
    ToggleStageUnversionedRoot,
    SwitchGitRepo(u64),
    ToggleBranchRepoExpand(u64),
    ToggleCommitRepoCollapse(u64),
    SelectGitLogRepo(u64),
    InitWorkspaceRepo,
    OpenSelectedSource,
    RecallLastCommit,
    CycleMessageHistory,
    ToggleReformatChecks,
    ToggleCommitOptions,
    Noop,
}

impl CommitE2Msg {
    /// Losslessly packs a Commit WP-E2 / DD-14 message into a `u64` route payload.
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
            Self::DiscardConfirm(id) => 25 | (id << 8),
            Self::DiscardCancel => 26,
            Self::StashApply(i) => 27 | (i << 8),
            Self::StashPopAt(i) => 28 | (i << 8),
            Self::StashDropPrompt(i) => 29 | (i << 8),
            Self::StashDropConfirm(i) => 30 | (i << 8),
            Self::StashDropCancel => 31,
            Self::StashDiff(i) => 32 | (i << 8),
            Self::MergeAcceptCurrent(id) => 33 | (id << 8),
            Self::MergeAcceptIncoming(id) => 34 | (id << 8),
            Self::MergeAcceptBoth(id) => 35 | (id << 8),
            Self::MergeUndo(id) => 36 | (id << 8),
            Self::MergePrevConflict => 37,
            Self::MergeNextConflict => 38,
            Self::MergeAcceptAllCurrent => 39,
            Self::MergeAcceptAllIncoming => 40,
            Self::MergeOpen3Pane => 41,
            Self::MergeApplyResolved => 42,
            Self::DiffToggleLine(raw) => 43 | (raw << 8),
            Self::DiffStageSelectedLines => 44,
            Self::DiffUnstageSelectedLines => 45,
            Self::DiffRevertSelectedLines => 46,
            Self::DiffClearLineSelection => 47,
            Self::CommitTreeSelect(id) => 48 | (id << 8),
            Self::BranchRebase(id) => 49 | (id << 8),
            Self::ToggleGroupMenu => 50,
            Self::ToggleMoreMenu => 51,
            Self::CloseMenu => 52,
            Self::SetGroupBy(mode) => 53 | (mode << 8),
            Self::OpenRowContextMenu(id) => 54 | (id << 8),
            Self::OpenStashContextMenu(idx) => 55 | (idx << 8),
            Self::RequestDiscardPath(id) => 56 | (id << 8),
            Self::RollbackSelected => 57,
            Self::OpenSelectedDiff => 58,
            Self::ToggleChangesRoot => 59,
            Self::ToggleUnversionedRoot => 60,
            Self::ToggleStageChangesRoot => 61,
            Self::ToggleStageUnversionedRoot => 62,
            Self::SwitchGitRepo(idx) => 63 | (idx << 8),
            Self::ToggleBranchRepoExpand(idx) => 64 | (idx << 8),
            Self::ToggleCommitRepoCollapse(idx) => 65 | (idx << 8),
            Self::SelectGitLogRepo(idx) => 66 | (idx << 8),
            Self::InitWorkspaceRepo => 67,
            Self::OpenSelectedSource => 68,
            Self::RecallLastCommit => 69,
            Self::CycleMessageHistory => 70,
            Self::ToggleReformatChecks => 71,
            Self::ToggleCommitOptions => 72,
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
            25 => Self::DiscardConfirm(arg),
            26 => Self::DiscardCancel,
            27 => Self::StashApply(arg),
            28 => Self::StashPopAt(arg),
            29 => Self::StashDropPrompt(arg),
            30 => Self::StashDropConfirm(arg),
            31 => Self::StashDropCancel,
            32 => Self::StashDiff(arg),
            33 => Self::MergeAcceptCurrent(arg),
            34 => Self::MergeAcceptIncoming(arg),
            35 => Self::MergeAcceptBoth(arg),
            36 => Self::MergeUndo(arg),
            37 => Self::MergePrevConflict,
            38 => Self::MergeNextConflict,
            39 => Self::MergeAcceptAllCurrent,
            40 => Self::MergeAcceptAllIncoming,
            41 => Self::MergeOpen3Pane,
            42 => Self::MergeApplyResolved,
            43 => Self::DiffToggleLine(arg),
            44 => Self::DiffStageSelectedLines,
            45 => Self::DiffUnstageSelectedLines,
            46 => Self::DiffRevertSelectedLines,
            47 => Self::DiffClearLineSelection,
            48 => Self::CommitTreeSelect(arg),
            49 => Self::BranchRebase(arg),
            50 => Self::ToggleGroupMenu,
            51 => Self::ToggleMoreMenu,
            52 => Self::CloseMenu,
            53 => Self::SetGroupBy(arg),
            54 => Self::OpenRowContextMenu(arg),
            55 => Self::OpenStashContextMenu(arg),
            56 => Self::RequestDiscardPath(arg),
            57 => Self::RollbackSelected,
            58 => Self::OpenSelectedDiff,
            59 => Self::ToggleChangesRoot,
            60 => Self::ToggleUnversionedRoot,
            61 => Self::ToggleStageChangesRoot,
            62 => Self::ToggleStageUnversionedRoot,
            63 => Self::SwitchGitRepo(arg),
            64 => Self::ToggleBranchRepoExpand(arg),
            65 => Self::ToggleCommitRepoCollapse(arg),
            66 => Self::SelectGitLogRepo(arg),
            67 => Self::InitWorkspaceRepo,
            68 => Self::OpenSelectedSource,
            69 => Self::RecallLastCommit,
            70 => Self::CycleMessageHistory,
            71 => Self::ToggleReformatChecks,
            72 => Self::ToggleCommitOptions,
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

/// Dispatches one WP-E2 / DD-14 Commit action to real repository and controller executors.
pub(crate) fn reduce_commit_e2(
    state: &mut WorkbenchState,
    msg: CommitE2Msg,
) -> Result<(), String> {
    match msg {
        CommitE2Msg::OpenDiff(path_id) => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            open_commit_file_diff(state, path_id)
        }
        CommitE2Msg::ToggleMode => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            state.shell.commit_composer.mode = match state.shell.commit_composer.mode {
                CommitPanelMode::Changelist => CommitPanelMode::Staging,
                CommitPanelMode::Staging => CommitPanelMode::Changelist,
            };
            Ok(())
        }
        CommitE2Msg::DivergedRebase => run_diverged_git_action(
            state, &["pull", "--rebase"], &tr("git-diverged-rebase-label"), &tr("git-diverged-rebase-done"),
        ),
        CommitE2Msg::DivergedMerge => run_diverged_git_action(
            state, &["pull", "--no-rebase"], &tr("git-diverged-merge-label"), &tr("git-diverged-merge-done"),
        ),
        CommitE2Msg::DivergedForceConfirm => run_force_with_lease_push(state),
        CommitE2Msg::DivergedCancel => { state.shell.update_prompt = None; Ok(()) }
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
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            state.shell.push_preview_open = true;
            Ok(())
        }
        CommitE2Msg::ClosePushPreview => { state.shell.push_preview_open = false; Ok(()) }
        CommitE2Msg::ConfirmPushPreview => confirm_push_preview(state),
        CommitE2Msg::AddToGitignore(path_id) => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            append_to_gitignore(state, path_id)
        }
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
        CommitE2Msg::StashSave => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            super::stash_history::save_current_stash(state)
        }
        CommitE2Msg::StashPop => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            super::stash_history::pop_latest_stash(state)
        }
        CommitE2Msg::FileHistory => super::stash_history::load_active_file_history(state),
        CommitE2Msg::ToggleBlame => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            state.shell.w6.blame_visible = !state.shell.w6.blame_visible;
            if state.shell.w6.blame_visible {
                crate::workbench_app::emit::editor::gutter_diff::request_blame_async(state, None);
            }
            Ok(())
        }
        CommitE2Msg::CherryPickLatest => super::stash_history::cherry_pick_latest_history(state),
        CommitE2Msg::RevertLatest => super::stash_history::revert_latest_history(state),
        CommitE2Msg::CompareBranches => super::stash_history::compare_head_with_default(state),
        other => reduce_dd14_msg(state, other),
    }
}

fn reduce_dd14_msg(state: &mut WorkbenchState, msg: CommitE2Msg) -> Result<(), String> {
    match msg {
        CommitE2Msg::DiscardConfirm(path_id) => confirm_discard_file(state, path_id),
        CommitE2Msg::DiscardCancel => { state.shell.commit_drawers.pending_discard_path = None; Ok(()) }
        CommitE2Msg::StashApply(i) => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            apply_stash_at(state, i as usize)
        }
        CommitE2Msg::StashPopAt(i) => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            pop_stash_at(state, i as usize)
        }
        CommitE2Msg::StashDropPrompt(i) => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            state.shell.commit_drawers.pending_drop_stash = Some(i as usize);
            Ok(())
        }
        CommitE2Msg::StashDropConfirm(i) => confirm_drop_stash_at(state, i as usize),
        CommitE2Msg::StashDropCancel => { state.shell.commit_drawers.pending_drop_stash = None; Ok(()) }
        CommitE2Msg::StashDiff(i) => {
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            view_stash_diff_at(state, i as usize)
        }
        CommitE2Msg::DiffToggleLine(raw) => {
            let (line, shift) = decode_stage_line(raw);
            if let Ok(mut c) = state.controller.try_borrow_mut() { c.git_log_mut().toggle_diff_line(line, shift); c.sync_diff_active(); }
            Ok(())
        }
        CommitE2Msg::DiffStageSelectedLines => apply_diff_selected_lines(state, DiffLineOp::Stage),
        CommitE2Msg::DiffUnstageSelectedLines => apply_diff_selected_lines(state, DiffLineOp::Unstage),
        CommitE2Msg::DiffRevertSelectedLines => apply_diff_selected_lines(state, DiffLineOp::Revert),
        CommitE2Msg::DiffClearLineSelection => {
            if let Ok(mut c) = state.controller.try_borrow_mut() { c.git_log_mut().clear_diff_line_selection(); c.sync_diff_active(); }
            Ok(())
        }
        CommitE2Msg::CommitTreeSelect(path_id) => {
            if let Some(path) = state.paths.try_borrow().ok().and_then(|p| p.get(path_id).map(str::to_owned)) { state.shell.commit_drawers.tree_nav.select_path(&path); }
            Ok(())
        }
        CommitE2Msg::BranchRebase(ref_id) => crate::workbench_app::messages::git_log_lsp::dispatch_branch_rebase(state, ref_id),
        other => reduce_w6_menu_msg(state, other),
    }
}

/// Dispatches Wave 6 menu, rollback, selected-diff, and dual-root bucket actions.
fn reduce_w6_menu_msg(state: &mut WorkbenchState, msg: CommitE2Msg) -> Result<(), String> {
    if let Some(handled) = try_reduce_multi_repo_msg(state, msg) {
        return handled;
    }
    match msg {
        CommitE2Msg::ToggleGroupMenu => {
            let open = state.shell.commit_drawers.active_menu == CommitMenuKind::GroupBy;
            state.shell.commit_drawers.active_menu = if open { CommitMenuKind::None } else { CommitMenuKind::GroupBy };
            Ok(())
        }
        CommitE2Msg::ToggleMoreMenu => {
            let open = state.shell.commit_drawers.active_menu == CommitMenuKind::More;
            state.shell.commit_drawers.active_menu = if open { CommitMenuKind::None } else { CommitMenuKind::More };
            Ok(())
        }
        CommitE2Msg::CloseMenu => { state.shell.commit_drawers.active_menu = CommitMenuKind::None; Ok(()) }
        CommitE2Msg::SetGroupBy(raw) => {
            state.shell.commit_group = commit_group_for_raw(raw);
            state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            Ok(())
        }
        CommitE2Msg::OpenRowContextMenu(path_id) => {
            if let Some(path) = state.paths.try_borrow().ok().and_then(|p| p.get(path_id).map(str::to_owned)) {
                state.shell.commit_drawers.tree_nav.select_path(&path);
                let target = CommitMenuKind::Row { path };
                state.shell.commit_drawers.active_menu = if state.shell.commit_drawers.active_menu == target { CommitMenuKind::None } else { target };
            }
            Ok(())
        }
        CommitE2Msg::OpenStashContextMenu(idx) => {
            let target = CommitMenuKind::StashRow { index: idx as usize };
            state.shell.commit_drawers.active_menu = if state.shell.commit_drawers.active_menu == target { CommitMenuKind::None } else { target };
            Ok(())
        }
        CommitE2Msg::RequestDiscardPath(path_id) => request_discard_path(state, path_id),
        CommitE2Msg::RollbackSelected => rollback_selected_file(state),
        CommitE2Msg::OpenSelectedDiff => open_selected_file_diff(state),
        CommitE2Msg::ToggleChangesRoot => { state.shell.commit_drawers.changes_root_collapsed = !state.shell.commit_drawers.changes_root_collapsed; Ok(()) }
        CommitE2Msg::ToggleUnversionedRoot => { state.shell.commit_drawers.unversioned_root_collapsed = !state.shell.commit_drawers.unversioned_root_collapsed; Ok(()) }
        CommitE2Msg::ToggleStageChangesRoot => { let r = toggle_stage_bucket(state, false); let _ = crate::workbench_app::controller::git_multi_repo::sync_git_multi_ui(state); r }
        CommitE2Msg::ToggleStageUnversionedRoot => { let r = toggle_stage_bucket(state, true); let _ = crate::workbench_app::controller::git_multi_repo::sync_git_multi_ui(state); r }
        other => reduce_merge_msg(state, other),
    }
}

fn commit_group_for_raw(raw: u64) -> crate::workbench_app::shell_state::CommitGroup {
    use crate::workbench_app::messages::Command;
    use crate::workbench_app::shell_state::CommitGroup;
    match match raw {
        0 => Command::GroupByStatus,
        2 => Command::GroupByFlat,
        _ => Command::GroupByDir,
    } {
        Command::GroupByStatus => CommitGroup::Status,
        Command::GroupByFlat => CommitGroup::Flat,
        _ => CommitGroup::Directory,
    }
}

fn try_reduce_multi_repo_msg(state: &mut WorkbenchState, msg: CommitE2Msg) -> Option<Result<(), String>> {
    if let Some(res) = super::actions_ops_w21::try_reduce_w21_msg(state, msg) { return Some(res); }
    match msg {
        CommitE2Msg::SwitchGitRepo(idx) | CommitE2Msg::ToggleBranchRepoExpand(idx)
        | CommitE2Msg::ToggleCommitRepoCollapse(idx) | CommitE2Msg::SelectGitLogRepo(idx) => {
            crate::workbench_app::controller::git_multi_repo::dispatch_multi_repo_action(state, msg, idx as usize);
            Some(Ok(()))
        }
        CommitE2Msg::InitWorkspaceRepo => {
            crate::workbench_app::controller::git_multi_repo::dispatch_multi_repo_action(state, msg, 0);
            Some(Ok(()))
        }
        _ => None,
    }
}
fn reduce_merge_msg(state: &mut WorkbenchState, msg: CommitE2Msg) -> Result<(), String> {
    match msg {
        CommitE2Msg::MergeAcceptCurrent(id) => merge_resolve_id(state, id as usize, MergeConflictAction::AcceptCurrent),
        CommitE2Msg::MergeAcceptIncoming(id) => merge_resolve_id(state, id as usize, MergeConflictAction::AcceptIncoming),
        CommitE2Msg::MergeAcceptBoth(id) => merge_resolve_id(state, id as usize, MergeConflictAction::AcceptBoth { current_first: true }),
        CommitE2Msg::MergeUndo(id) => merge_undo_id(state, id as usize),
        CommitE2Msg::MergePrevConflict => { if let Ok(mut c) = state.controller.try_borrow_mut() { c.git_log_mut().step_merge_conflict(-1); c.sync_diff_active(); } Ok(()) }
        CommitE2Msg::MergeNextConflict => { if let Ok(mut c) = state.controller.try_borrow_mut() { c.git_log_mut().step_merge_conflict(1); c.sync_diff_active(); } Ok(()) }
        CommitE2Msg::MergeAcceptAllCurrent => { if let Ok(mut c) = state.controller.try_borrow_mut() { c.git_log_mut().resolve_all_merge_conflicts(MergeConflictAction::AcceptCurrent); c.sync_diff_active(); } Ok(()) }
        CommitE2Msg::MergeAcceptAllIncoming => { if let Ok(mut c) = state.controller.try_borrow_mut() { c.git_log_mut().resolve_all_merge_conflicts(MergeConflictAction::AcceptIncoming); c.sync_diff_active(); } Ok(()) }
        CommitE2Msg::MergeOpen3Pane => { if let Ok(mut c) = state.controller.try_borrow_mut() { c.git_log_mut().sync_active_merge_session(); c.sync_diff_active(); } Ok(()) }
        CommitE2Msg::MergeApplyResolved => merge_apply_resolved(state),
        _ => Ok(()),
    }
}
