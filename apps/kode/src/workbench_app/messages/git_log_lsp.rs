// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 reducer handlers and route registrations for Git Log popups, Diff jump, and LSP UI.

#[path = "git_branch.rs"]
mod git_branch;
#[path = "git_log_lsp/lsp_actions.rs"]
mod lsp_actions;

use kode_core::i18n::ArgValue;
use kode_git::CommitHandle;
use kode_lsp::CompletionEditMode;
use kpui::kernel::RegisterError;
use kpui::platform::PlatformCommand;
use kpui::prelude::{AppSetup, Route, ValueState};

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::controller::CommitMenuExecution;
use crate::workbench_app::emit::bottom::git_log::GitLogW9Routes;
use crate::workbench_app::emit::bottom::git_log::log_models::{
    CommitMenuAction, DatePreset, GitLogFilterDropdown,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind};

/// Typed Wave 9 messages multiplexed through `WorkbenchMsg::W9` to keep `messages.rs` compact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum W9Msg {
    GitLogToggleDropdown(u64),
    GitLogSelectBranchFilter(u64),
    GitLogSelectAuthorFilter(u64),
    GitLogSelectDatePreset(u64),
    GitLogSelectPathFilter(u64),
    GitLogClearFilterDim(u64),
    GitLogOpenCommitMenu(u64),
    GitLogCommitMenuAction(u64),
    GitLogConfirmResetHard,
    GitLogCancelResetHard,
    GitLogRepoOpContinue,
    GitLogRepoOpAbort,
    LspPillClick,
    LspTrustApprove,
    LspTrustDismiss,
    LspClosePopups,
    LspConfirmRename,
    LspAcceptCompletion(usize),
    LspJumpPeek(usize),
    LspApplyCodeAction(usize),
    LspJumpWorkspaceSymbol(usize),
    CommitDiscardFile(u64),
    BranchMerge(u64),
    BranchDelete(u64),
    BranchForceDelete(u64),
    BranchScrollPage(i64),
    BranchToggleFavorite(u64),
    BranchOpenWorktreeDialog,
}

/// Route handles for Wave 9 inline Commit quick-actions and Branch popup operations.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExtraW9Routes {
    pub(crate) commit_discard_file: Route<u64>,
    pub(crate) branch_merge: Route<u64>,
    pub(crate) branch_delete: Route<u64>,
    #[allow(dead_code, reason = "Bound by Force Delete (-D) confirmation prompt")]
    pub(crate) branch_force_delete: Route<u64>,
    pub(crate) branch_scroll_page: Route<u64>,
    pub(crate) branch_toggle_favorite: Route<u64>,
    pub(crate) branch_worktrees: Route<u64>,
}

/// Route handles backing the clickable Wave 9 LSP status pill and floating overlays.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LspW9Routes {
    pub(crate) pill_click: Route<u64>,
    pub(crate) trust_approve: Route<u64>,
    pub(crate) trust_dismiss: Route<u64>,
    pub(crate) close_popups: Route<u64>,
    pub(crate) confirm_rename: Route<u64>,
    pub(crate) accept_completion: Route<u64>,
    pub(crate) jump_peek: Route<u64>,
    pub(crate) apply_code_action: Route<u64>,
    pub(crate) jump_workspace_symbol: Route<u64>,
}

/// Registers every Wave 9 Git Log filter dropdown, commit menu, reset guard, and repo-op route.
pub(super) fn register_git_log_w9_routes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<GitLogW9Routes, RegisterError> {
    Ok(GitLogW9Routes {
        toggle_dropdown: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogToggleDropdown(r)))?),
        select_branch_filter: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogSelectBranchFilter(r)))?),
        select_author_filter: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogSelectAuthorFilter(r)))?),
        select_date_preset: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogSelectDatePreset(r)))?),
        select_path_filter: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogSelectPathFilter(r)))?),
        clear_filter_dimension: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogClearFilterDim(r)))?),
        open_commit_menu: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(r)))?),
        commit_menu_action: Some(setup.route(|r| WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(r)))?),
        confirm_reset_hard: Some(setup.route(|_| WorkbenchMsg::W9(W9Msg::GitLogConfirmResetHard))?),
        cancel_reset_hard: Some(setup.route(|_| WorkbenchMsg::W9(W9Msg::GitLogCancelResetHard))?),
        repo_op_continue: Some(setup.route(|_| WorkbenchMsg::W9(W9Msg::GitLogRepoOpContinue))?),
        repo_op_abort: Some(setup.route(|_| WorkbenchMsg::W9(W9Msg::GitLogRepoOpAbort))?),
    })
}

/// Registers every Wave 9 LSP statusbar pill and overlay interaction route.
pub(super) fn register_lsp_w9_routes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<LspW9Routes, RegisterError> {
    Ok(LspW9Routes {
        pill_click: setup.route(|_| WorkbenchMsg::W9(W9Msg::LspPillClick))?,
        trust_approve: setup.route(|_| WorkbenchMsg::W9(W9Msg::LspTrustApprove))?,
        trust_dismiss: setup.route(|_| WorkbenchMsg::W9(W9Msg::LspTrustDismiss))?,
        close_popups: setup.route(|_| WorkbenchMsg::W9(W9Msg::LspClosePopups))?,
        confirm_rename: setup.route(|_| WorkbenchMsg::W9(W9Msg::LspConfirmRename))?,
        accept_completion: setup
            .route(|r| WorkbenchMsg::W9(W9Msg::LspAcceptCompletion(r as usize)))?,
        jump_peek: setup.route(|r| WorkbenchMsg::W9(W9Msg::LspJumpPeek(r as usize)))?,
        apply_code_action: setup
            .route(|r| WorkbenchMsg::W9(W9Msg::LspApplyCodeAction(r as usize)))?,
        jump_workspace_symbol: setup
            .route(|r| WorkbenchMsg::W9(W9Msg::LspJumpWorkspaceSymbol(r as usize)))?,
    })
}

/// Registers Wave 9 inline Commit discard and Branch popup merge/delete routes.
pub(super) fn register_extra_w9_routes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<ExtraW9Routes, RegisterError> {
    Ok(ExtraW9Routes {
        commit_discard_file: setup.route(|r| WorkbenchMsg::W9(W9Msg::CommitDiscardFile(r)))?,
        branch_merge: setup.route(|r| WorkbenchMsg::W9(W9Msg::BranchMerge(r)))?,
        branch_delete: setup.route(|r| WorkbenchMsg::W9(W9Msg::BranchDelete(r)))?,
        branch_force_delete: setup.route(|r| WorkbenchMsg::W9(W9Msg::BranchForceDelete(r)))?,
        branch_scroll_page: setup.route(|r| {
            let delta = if r == 0 { -10 } else { 10 };
            WorkbenchMsg::W9(W9Msg::BranchScrollPage(delta))
        })?,
        branch_toggle_favorite: setup
            .route(|r| WorkbenchMsg::W9(W9Msg::BranchToggleFavorite(r)))?,
        branch_worktrees: setup.route(|_| WorkbenchMsg::W9(W9Msg::BranchOpenWorktreeDialog))?,
    })
}

/// Dispatches Wave 9 messages, returning `Ok(None)` when handled or `Ok(Some(msg))` otherwise.
pub(super) fn try_reduce_w9(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<Option<WorkbenchMsg>, String> {
    let Some(message) = super::chrome_layout::try_reduce_w10(state, message)? else {
        return Ok(None);
    };
    if message == WorkbenchMsg::CloseOverlays {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            let log = c.git_log_mut();
            log.close_commit_menu();
            log.close_filter_dropdown();
            log.cancel_destructive_reset();
        }
        state.lsp_bridge.close_popups();
        state.lsp_bridge.dismiss_trust_prompt();
        return Ok(Some(message));
    }
    let WorkbenchMsg::W9(msg) = message else {
        return Ok(Some(message));
    };
    git_log_lsp(state, msg)?;
    Ok(None)
}

/// Dispatches a `W9Msg` action directly from keyboard handlers inside transient LSP popups.
pub(crate) fn dispatch_w9_action(state: &mut WorkbenchState, msg: W9Msg) -> Result<(), String> {
    git_log_lsp(state, msg)
}

fn git_log_lsp(state: &mut WorkbenchState, msg: W9Msg) -> Result<(), String> {
    match msg {
        W9Msg::LspPillClick => handle_lsp_pill_click(state),
        W9Msg::LspTrustApprove => reduce_lsp_trust_approve(state)?,
        W9Msg::LspTrustDismiss => state.lsp_bridge.dismiss_trust_prompt(),
        W9Msg::LspClosePopups => state.lsp_bridge.close_popups(),
        W9Msg::LspConfirmRename => lsp_actions::reduce_lsp_confirm_rename(state)?,
        W9Msg::LspAcceptCompletion(idx) => apply_lsp_completion(state, idx)?,
        W9Msg::LspJumpPeek(idx) => lsp_actions::reduce_lsp_jump_peek(state, idx)?,
        W9Msg::LspApplyCodeAction(idx) => lsp_actions::reduce_lsp_apply_code_action(state, idx)?,
        W9Msg::LspJumpWorkspaceSymbol(idx) => {
            lsp_actions::reduce_lsp_jump_workspace_symbol(state, idx)?;
        }
        W9Msg::CommitDiscardFile(path_id) => reduce_commit_discard_file(state, path_id)?,
        W9Msg::BranchMerge(ref_id) => git_branch::reduce_branch_merge(state, ref_id)?,
        W9Msg::BranchDelete(ref_id) => git_branch::reduce_branch_delete(state, ref_id, false)?,
        W9Msg::BranchForceDelete(ref_id) => {
            git_branch::reduce_branch_delete(state, ref_id, true)?;
        }
        W9Msg::BranchScrollPage(delta) => {
            git_branch::reduce_branch_scroll_page(state, delta);
        }
        W9Msg::BranchToggleFavorite(ref_id) => {
            git_branch::reduce_branch_toggle_favorite(state, ref_id)?;
        }
        W9Msg::BranchOpenWorktreeDialog => {
            git_branch::reduce_branch_open_worktrees(state)?;
        }
        git_msg => reduce_git_log_w9(state, git_msg)?,
    }
    Ok(())
}

fn reduce_git_log_w9(state: &mut WorkbenchState, msg: W9Msg) -> Result<(), String> {
    match msg {
        W9Msg::GitLogToggleDropdown(raw) => {
            if let Some(dropdown) = GitLogFilterDropdown::from_raw(raw) {
                super::reduce::with_controller(state, |c| {
                    c.git_log_mut().toggle_filter_dropdown(dropdown);
                    Ok(())
                })?;
            }
        }
        W9Msg::GitLogSelectBranchFilter(path_id) => {
            let value = lookup_interned(state, path_id);
            super::reduce::with_controller(state, |c| {
                c.git_log_mut().select_branch_dropdown(value)
            })?;
        }
        W9Msg::GitLogSelectAuthorFilter(path_id) => {
            let value = lookup_interned(state, path_id);
            super::reduce::with_controller(state, |c| c.git_log_mut().select_author_filter(value))?;
        }
        W9Msg::GitLogSelectDatePreset(raw) => {
            let preset = DatePreset::ALL
                .get(raw as usize)
                .copied()
                .unwrap_or(DatePreset::All);
            super::reduce::with_controller(state, |c| c.git_log_mut().select_date_preset(preset))?;
        }
        W9Msg::GitLogSelectPathFilter(path_id) => {
            let value = lookup_interned(state, path_id);
            super::reduce::with_controller(state, |c| c.git_log_mut().select_path_filter(value))?;
        }
        W9Msg::GitLogClearFilterDim(raw) => reduce_clear_filter_dim(state, raw)?,
        W9Msg::GitLogOpenCommitMenu(raw_handle) => {
            super::reduce::with_controller(state, |c| {
                c.git_log_mut()
                    .open_commit_menu(CommitHandle::new(raw_handle))
            })?;
        }
        W9Msg::GitLogCommitMenuAction(raw) => reduce_commit_menu_action(state, raw)?,
        W9Msg::GitLogConfirmResetHard => {
            let outcome = {
                let mut c = super::reduce::controller_mut(state)?;
                let res = c.git_log_mut().confirm_destructive_reset()?;
                c.refresh_git_state();
                res
            };
            apply_commit_menu_outcome(state, outcome);
        }
        W9Msg::GitLogCancelResetHard => {
            super::reduce::with_controller(state, |c| {
                c.git_log_mut().cancel_destructive_reset();
                Ok(())
            })?;
        }
        W9Msg::GitLogRepoOpContinue => {
            let notice = {
                let mut c = super::reduce::controller_mut(state)?;
                let msg = c.git_log_mut().continue_repo_op()?;
                c.refresh_git_state();
                msg
            };
            state.shell.notice = Some(notice);
        }
        W9Msg::GitLogRepoOpAbort => {
            let notice = {
                let mut c = super::reduce::controller_mut(state)?;
                let msg = c.git_log_mut().abort_repo_op()?;
                c.refresh_git_state();
                msg
            };
            state.shell.notice = Some(notice);
        }
        _ => {}
    }
    Ok(())
}

fn reduce_lsp_trust_approve(state: &mut WorkbenchState) -> Result<(), String> {
    use crate::workbench_app::lsp_bridge::LspRuntimeStatus;
    let Some(server) = state.lsp_bridge.approve_pending_prompt() else {
        return Ok(());
    };
    state.shell.settings.workspace_trusted = true;
    if !state.shell.settings.lsp_enabled {
        let status = {
            let mut c = super::reduce::controller_mut(state)?;
            c.set_workspace_trust(true);
            c.lsp_status_label()
        };
        state.shell.settings.lsp_status_label = status;
        state.lsp_bridge.set_runtime_status(LspRuntimeStatus::Idle);
        state.shell.notice = Some(tr("dialog-lsp-trusted-disabled"));
        return Ok(());
    }
    let program = server.resolved_path.to_string_lossy().into_owned();
    let (status, start_res) = {
        let mut c = super::reduce::controller_mut(state)?;
        c.set_workspace_trust(true);
        let res = c.start_consented_lsp_server(&program, &server.args);
        (c.lsp_status_label(), res)
    };
    state.shell.settings.lsp_status_label = status;
    match start_res {
        Ok(()) => {
            state.lsp_bridge.set_runtime_status(LspRuntimeStatus::Running);
            state.shell.notice = Some(tr_args("dialog-lsp-trusted-started", &[("name", ArgValue::Str(&server.server_name))]));
        }
        Err(err) => {
            state.lsp_bridge.set_runtime_status(LspRuntimeStatus::Failed(err.clone()));
            state.shell.notice = Some(tr_args(
                "dialog-lsp-trusted-failed",
                &[("name", ArgValue::Str(&server.server_name)), ("err", ArgValue::Str(&err))],
            ));
        }
    }
    Ok(())
}

fn reduce_clear_filter_dim(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let Some(dim) = GitLogFilterDropdown::from_raw(raw) else {
        return Ok(());
    };
    super::reduce::with_controller(state, |c| match dim {
        GitLogFilterDropdown::Branch => c.git_log_mut().select_branch_dropdown(None),
        GitLogFilterDropdown::Author => c.git_log_mut().select_author_filter(None),
        GitLogFilterDropdown::Date => c.git_log_mut().select_date_preset(DatePreset::All),
        GitLogFilterDropdown::Path => c.git_log_mut().select_path_filter(None),
        GitLogFilterDropdown::None => Ok(()),
    })
}

fn reduce_commit_menu_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let Some(action) = CommitMenuAction::ALL.get(raw as usize).copied() else {
        return Ok(());
    };
    let outcome = {
        let mut c = super::reduce::controller_mut(state)?;
        let res = c.git_log_mut().execute_commit_menu_action(action)?;
        if matches!(
            res,
            CommitMenuExecution::Completed { .. } | CommitMenuExecution::EnteredConflict { .. }
        ) {
            c.refresh_git_state();
        }
        res
    };
    apply_commit_menu_outcome(state, outcome);
    Ok(())
}

fn apply_commit_menu_outcome(state: &mut WorkbenchState, outcome: CommitMenuExecution) {
    match outcome {
        CommitMenuExecution::CopiedToClipboard { label, text } => {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            let item = tr(label);
            state.shell.notice = Some(tr_args("git-copied-item", &[("label", ArgValue::Str(&item))]));
        }
        CommitMenuExecution::RequestCreateBranch { target_oid, short_oid } => {
            state.shell.open_popup = Some(PopupKind::Branch);
            state.shell.new_branch_open = true;
            state.shell.new_branch_error = None;
            state.shell.w6.pending_branch_base = Some((target_oid, short_oid.clone()));
            state.shell.notice = Some(tr_args("git-create-branch-from", &[("short", ArgValue::Str(&short_oid))]));
        }
        CommitMenuExecution::NeedsDestructiveConfirm(_) => {}
        CommitMenuExecution::Completed { notice } => {
            state.shell.notice = Some(notice);
        }
        CommitMenuExecution::EnteredConflict { banner } => {
            state.shell.notice = Some(banner.title);
        }
        CommitMenuExecution::Rejected { reason } => {
            state.shell.notice = Some(reason);
        }
    }
}

/// Jumps from the active Diff viewer hunk (`F4` or toolbar icon) directly into the source file.
pub(crate) fn jump_diff_to_source(state: &mut WorkbenchState) -> Result<(), String> {
    let target = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.git_log().jump_to_source_location());
    let Some((rel_path, line, col)) = target else {
        return Ok(());
    };
    super::reduce::with_controller(state, |c| {
        c.git_log_mut().close_diff();
        c.sync_diff_active();
        c.open_file_at(&rel_path, line, col).map(|_| ())
    })?;
    state.shell.preview_active = false;
    state.shell.active_input = ActiveInput::Editor;
    Ok(())
}

/// Opens the trust prompt for untrusted workspaces or toggles Problems for ready/issue states.
fn handle_lsp_pill_click(state: &mut WorkbenchState) {
    let trusted = state.shell.settings.workspace_trusted;
    if !trusted {
        let root_opt = state
            .controller
            .try_borrow()
            .ok()
            .map(|c| std::path::PathBuf::from(c.workspace_root_str()));
        if let Some(root) = root_opt {
            state.lsp_bridge.refresh_discovery(&[]);
            if let Some(server_name) = state.lsp_bridge.first_discovered_name() {
                let _ = state.lsp_bridge.request_server_launch(&server_name, &root);
            }
        }
        if state.lsp_bridge.pending_trust_prompt().is_none() {
            state.shell.settings_open = true;
            state.shell.settings_category = 6;
        }
        return;
    }
    state.shell.activate_panel(PanelId::Problems);
}

/// Applies the selected LSP completion transaction atomically against the active document.
fn apply_lsp_completion(state: &mut WorkbenchState, row_index: usize) -> Result<(), String> {
    let Some((source, version)) = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_document_snapshot())
    else {
        return Ok(());
    };
    state.lsp_bridge.select_completion_row(row_index);
    match state.lsp_bridge.accept_completion(
        &source,
        version,
        state.ime_composing,
        CompletionEditMode::Insert,
    ) {
        Ok(tx) => {
            super::reduce::with_controller(state, |c| {
                c.apply_lsp_text_edits(tx.document_version, &tx.edits)
            })?;
        }
        Err(_) => {
            state.shell.notice = Some(tr("dialog-lsp-completion-suppressed"));
        }
    }
    Ok(())
}

fn reduce_commit_discard_file(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    let Some(path) = lookup_interned(state, path_id) else {
        return Ok(());
    };
    let record = super::reduce::controller_mut(state)?.discard_file_with_backup(&path)?;
    state.shell.notice = Some(if record.backup_path.is_dir() {
        tr_args("git-discard-restored-deleted", &[("path", ArgValue::Str(&record.path))])
    } else {
        let backup = record.backup_path.display().to_string();
        tr_args("git-discard-restored-backup", &[("path", ArgValue::Str(&record.path)), ("backup", ArgValue::Str(&backup))])
    });
    Ok(())
}

/// Syncs the Wave 9 LSP staleness fence with the active document path and buffer revision.
pub(super) fn sync_lsp_active_doc(state: &mut WorkbenchState) {
    let info = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_nav_location().zip(c.active_document_identity()));
    if let Some(((path, _, _), (_, rev))) = info {
        state.lsp_bridge.on_document_changed(path, rev);
    }
}

fn lookup_interned(state: &WorkbenchState, path_id: u64) -> Option<String> {
    state
        .paths
        .try_borrow()
        .ok()
        .and_then(|paths| paths.get(path_id).map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
}
