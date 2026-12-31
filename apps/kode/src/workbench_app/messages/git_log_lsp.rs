// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 reducer handlers and route registrations for Git Log popups, Diff jump, and LSP UI.

#[path = "git_branch.rs"]
mod git_branch;
#[cfg(test)]
#[path = "git_log_lsp/inline_conflict_action.rs"]
mod inline_conflict_action;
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
    LspClosePopups,
    LspConfirmRename,
    LspAcceptCompletion(usize),
    LspJumpPeek(usize),
    LspApplyCodeAction(usize),
    LspJumpWorkspaceSymbol(usize),
    OpenQuickFixMenu,
    ProblemsQuickFix(u64),
    ProblemsAction(u64),
    #[cfg(test)]
    InlineConflictAction(u64),
    CommitDiscardFile(u64),
    BranchMerge(u64),
    BranchDelete(u64),
    BranchForceDelete(u64),
    BranchScrollPage(i64),
    BranchToggleFavorite(u64),
    BranchToggleRemote,
    BranchOpenWorktreeDialog,
    BranchToggleMenu(u64),
    BranchCheckoutTagOrRevision,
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
    pub(crate) branch_toggle_remote: Route<u64>,
    pub(crate) branch_worktrees: Route<u64>,
    pub(crate) branch_toggle_menu: Route<u64>,
    pub(crate) branch_checkout_tag: Route<u64>,
}

/// Route handles backing the clickable Wave 9 LSP status pill and floating overlays.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LspW9Routes {
    pub(crate) pill_click: Route<u64>,
    pub(crate) close_popups: Route<u64>,
    pub(crate) confirm_rename: Route<u64>,
    pub(crate) accept_completion: Route<u64>,
    pub(crate) jump_peek: Route<u64>,
    pub(crate) apply_code_action: Route<u64>, pub(crate) open_quick_fix_menu: Route<u64>,
    pub(crate) jump_workspace_symbol: Route<u64>,
    pub(crate) problems_quick_fix: Route<u64>,
    pub(crate) problems_action: Route<u64>,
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
        close_popups: setup.route(|_| WorkbenchMsg::W9(W9Msg::LspClosePopups))?,
        confirm_rename: setup.route(|_| WorkbenchMsg::W9(W9Msg::LspConfirmRename))?,
        accept_completion: setup.route(|r| WorkbenchMsg::W9(W9Msg::LspAcceptCompletion(r as usize)))?,
        jump_peek: setup.route(|r| WorkbenchMsg::W9(W9Msg::LspJumpPeek(r as usize)))?,
        apply_code_action: setup.route(|r| WorkbenchMsg::W9(W9Msg::LspApplyCodeAction(r as usize)))?,
        open_quick_fix_menu: setup.route(|_| WorkbenchMsg::W9(W9Msg::OpenQuickFixMenu))?,
        jump_workspace_symbol: setup.route(|r| WorkbenchMsg::W9(W9Msg::LspJumpWorkspaceSymbol(r as usize)))?,
        problems_quick_fix: setup.route(|r| WorkbenchMsg::W9(W9Msg::ProblemsQuickFix(r)))?,
        problems_action: setup.route(|r| WorkbenchMsg::W9(W9Msg::ProblemsAction(r)))?,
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
        branch_toggle_favorite: setup.route(|r| WorkbenchMsg::W9(W9Msg::BranchToggleFavorite(r)))?,
        branch_toggle_remote: setup.route(|_| WorkbenchMsg::W9(W9Msg::BranchToggleRemote))?,
        branch_worktrees: setup.route(|_| WorkbenchMsg::W9(W9Msg::BranchOpenWorktreeDialog))?,
        branch_toggle_menu: setup.route(|r| WorkbenchMsg::W9(W9Msg::BranchToggleMenu(r)))?,
        branch_checkout_tag: setup.route(|_| WorkbenchMsg::W9(W9Msg::BranchCheckoutTagOrRevision))?,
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
            log.cancel_tag_prompt();
            log.close_branch_menu();
            log.cancel_branch_delete();
            log.cancel_reset_modal();
            log.cancel_reword_prompt();
        }
        state.lsp_bridge.close_popups();
        state.shell.w6.branch_menu_ref = None;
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
        W9Msg::LspClosePopups => state.lsp_bridge.close_popups(),
        W9Msg::LspConfirmRename => lsp_actions::reduce_lsp_confirm_rename(state)?,
        W9Msg::LspAcceptCompletion(idx) => apply_lsp_completion(state, idx)?,
        W9Msg::LspJumpPeek(idx) => lsp_actions::reduce_lsp_jump_peek(state, idx)?,
        W9Msg::LspApplyCodeAction(idx) => lsp_actions::reduce_lsp_apply_code_action(state, idx)?,
        W9Msg::OpenQuickFixMenu => lsp_actions::reduce_open_quick_fix_menu(state),
        W9Msg::LspJumpWorkspaceSymbol(idx) => lsp_actions::reduce_lsp_jump_workspace_symbol(state, idx)?,
        W9Msg::ProblemsQuickFix(loc_id) => lsp_actions::reduce_problems_quick_fix(state, loc_id)?,
        W9Msg::ProblemsAction(payload) => lsp_actions::reduce_problems_action(state, payload)?,
        #[cfg(test)]
        W9Msg::InlineConflictAction(packed) => inline_conflict_action::reduce_inline_conflict_action(state, packed)?,
        W9Msg::CommitDiscardFile(path_id) => reduce_commit_discard_file(state, path_id)?,
        W9Msg::BranchMerge(ref_id) => git_branch::reduce_branch_merge(state, ref_id)?,
        W9Msg::BranchDelete(ref_id) => git_branch::reduce_branch_delete(state, ref_id, false)?,
        W9Msg::BranchForceDelete(ref_id) => git_branch::reduce_branch_delete(state, ref_id, true)?,
        W9Msg::BranchScrollPage(delta) => git_branch::reduce_branch_scroll_page(state, delta),
        W9Msg::BranchToggleFavorite(ref_id) => git_branch::reduce_branch_toggle_favorite(state, ref_id)?,
        W9Msg::BranchToggleRemote => {
            state.shell.w6.branch_remote_collapsed = !state.shell.w6.branch_remote_collapsed;
            state.shell.w6.branch_popup_scroll = 0;
        }
        W9Msg::BranchOpenWorktreeDialog => git_branch::reduce_branch_open_worktrees(state)?,
        W9Msg::BranchToggleMenu(ref_id) => git_branch::reduce_branch_toggle_menu(state, ref_id),
        W9Msg::BranchCheckoutTagOrRevision => git_branch::reduce_branch_checkout_tag(state)?,
        git_msg => reduce_git_log_w9(state, git_msg)?,
    }
    Ok(())
}

fn reduce_git_log_w9(state: &mut WorkbenchState, msg: W9Msg) -> Result<(), String> {
    match msg {
        W9Msg::GitLogToggleDropdown(raw) => {
            if let Some(dropdown) = GitLogFilterDropdown::from_raw(raw) {
                if dropdown.is_open() {
                    super::menu_bar::dismiss_commit_popups(state);
                    state.shell.diff_options_open = false;
                    if state.shell.open_popup.is_some() {
                        state.shell.close_popup();
                    }
                }
                super::reduce::with_controller(state, |c| { c.git_log_mut().toggle_filter_dropdown(dropdown); Ok(()) })?;
            }
        }
        W9Msg::GitLogSelectBranchFilter(id) => {
            let v = lookup_interned(state, id);
            super::reduce::with_controller(state, |c| { c.git_log_mut().select_branch_dropdown_async(v); Ok(()) })?;
        }
        W9Msg::GitLogSelectAuthorFilter(id) => {
            let v = lookup_interned(state, id);
            super::reduce::with_controller(state, |c| { c.git_log_mut().select_author_filter_async(v); Ok(()) })?;
        }
        W9Msg::GitLogSelectDatePreset(raw) => {
            let preset = DatePreset::ALL.get(raw as usize).copied().unwrap_or(DatePreset::All);
            super::reduce::with_controller(state, |c| { c.git_log_mut().select_date_preset_async(preset); Ok(()) })?;
        }
        W9Msg::GitLogSelectPathFilter(id) => {
            let v = lookup_interned(state, id);
            super::reduce::with_controller(state, |c| { c.git_log_mut().select_path_filter_async(v); Ok(()) })?;
        }
        W9Msg::GitLogClearFilterDim(raw) => reduce_clear_filter_dim(state, raw)?,
        W9Msg::GitLogOpenCommitMenu(raw) => {
            super::menu_bar::dismiss_competing_popups(state);
            state.shell.panel_focus = Some(PanelId::Git);
            state.shell.w6.explorer_tree_focused = false;
            super::reduce::with_controller(state, |c| c.git_log_mut().open_commit_menu(CommitHandle::new(raw)))?;
        }
        W9Msg::GitLogCommitMenuAction(raw) => reduce_commit_menu_action(state, raw)?,
        W9Msg::GitLogConfirmResetHard => {
            let outcome = {
                let mut c = super::reduce::controller_mut(state)?;
                let res = c.git_log_mut().confirm_destructive_reset()?;
                c.request_git_async_refresh();
                res
            };
            apply_commit_menu_outcome(state, outcome);
        }
        W9Msg::GitLogCancelResetHard => {
            super::reduce::with_controller(state, |c| { c.git_log_mut().cancel_destructive_reset(); Ok(()) })?;
        }
        W9Msg::GitLogRepoOpContinue => {
            let notice = {
                let mut c = super::reduce::controller_mut(state)?;
                let msg = c.git_log_mut().continue_repo_op()?;
                c.request_git_async_refresh();
                msg
            };
            state.shell.notice = Some(notice);
        }
        W9Msg::GitLogRepoOpAbort => {
            let notice = {
                let mut c = super::reduce::controller_mut(state)?;
                let msg = c.git_log_mut().abort_repo_op()?;
                c.request_git_async_refresh();
                msg
            };
            state.shell.notice = Some(notice);
        }
        _ => {}
    }
    Ok(())
}

fn reduce_clear_filter_dim(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let Some(dim) = GitLogFilterDropdown::from_raw(raw) else {
        return Ok(());
    };
    super::reduce::with_controller(state, |c| {
        match dim {
            GitLogFilterDropdown::Branch => c.git_log_mut().select_branch_dropdown_async(None),
            GitLogFilterDropdown::Author => c.git_log_mut().select_author_filter_async(None),
            GitLogFilterDropdown::Date => c.git_log_mut().select_date_preset_async(DatePreset::All),
            GitLogFilterDropdown::Path => c.git_log_mut().select_path_filter_async(None),
            GitLogFilterDropdown::None => {}
        }
        Ok(())
    })
}

fn reduce_commit_menu_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let Some(action) = CommitMenuAction::ALL.get(raw as usize).copied() else {
        return Ok(());
    };
    let outcome = {
        let mut c = super::reduce::controller_mut(state)?;
        let res = c.git_log_mut().execute_commit_menu_action(action)?;
        if action == CommitMenuAction::CompareWithLocal {
            c.sync_diff_active();
        }
        if matches!(
            res,
            CommitMenuExecution::Completed { .. } | CommitMenuExecution::EnteredConflict { .. }
        ) {
            c.request_git_async_refresh();
        }
        res
    };
    apply_commit_menu_outcome(state, outcome);
    Ok(())
}

fn apply_commit_menu_outcome(state: &mut WorkbenchState, outcome: CommitMenuExecution) {
    use crate::workbench_app::services::notifications::ToastSeverity;
    let push_toast = |state: &mut WorkbenchState, sev: ToastSeverity, msg: &str| {
        state.shell.notifications.push_bridged_notice(sev, msg, "Git", super::feedback::current_epoch_ms());
        state.shell.notice = Some(msg.to_owned());
    };
    match outcome {
        CommitMenuExecution::CopiedToClipboard { label, text } => {
            // Show only the patch basename in the toast body so 96-char toast elision never clips `.patch`.
            let (notice, toast) = if label == "git-w25-patch-created" {
                let name = std::path::Path::new(&text).file_name().and_then(std::ffi::OsStr::to_str).unwrap_or(&text);
                (tr_args(label, &[("path", ArgValue::Str(&text))]), tr_args(label, &[("path", ArgValue::Str(name))]))
            } else {
                let item = tr(label);
                let msg = tr_args("git-copied-item", &[("label", ArgValue::Str(&item))]);
                (msg.clone(), msg)
            };
            state.pending_commands.push(PlatformCommand::SetClipboardText { text });
            state.shell.notifications.push_bridged_notice(ToastSeverity::Success, &toast, "Git", super::feedback::current_epoch_ms());
            state.shell.notice = Some(notice);
        }
        CommitMenuExecution::RequestCreateBranch { target_oid, short_oid, repo_root } => {
            state.shell.open_popup = Some(PopupKind::Branch);
            state.shell.new_branch_name.clear();
            state.shell.new_branch_open = true; state.shell.new_branch_error = None;
            state.shell.active_input = ActiveInput::NewBranch;
            state.shell.w6.pending_branch_base = Some((target_oid, short_oid.clone()));
            state.shell.w6.pending_branch_base_repo = (!repo_root.as_os_str().is_empty()).then_some(repo_root);
            state.shell.notice = Some(tr_args("git-create-branch-from", &[("short", ArgValue::Str(&short_oid))]));
        }
        CommitMenuExecution::NeedsDestructiveConfirm(_) => {}
        CommitMenuExecution::OpenedUi { notice } => {
            state.shell.notice = (!notice.is_empty()).then_some(notice);
        }
        CommitMenuExecution::Completed { notice } => { state.shell.notice = Some(notice); }
        CommitMenuExecution::EnteredConflict { banner } => { push_toast(state, ToastSeverity::Warning, &banner.title); }
        CommitMenuExecution::Rejected { reason } => { push_toast(state, ToastSeverity::Error, &reason); }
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
        let ws_rel = crate::workbench_app::emit::project::commit::actions_ops::repo_rel_to_workspace_rel(c, &rel_path);
        c.git_log_mut().close_diff();
        c.sync_diff_active();
        c.open_file_at(&ws_rel, line, col).map(|_| ())
    })?;
    state.shell.preview_active = false;
    state.shell.active_input = ActiveInput::Editor;
    Ok(())
}

/// Opens the Problems panel from the language service status indicator.
fn handle_lsp_pill_click(state: &mut WorkbenchState) {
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
    let cursor = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_nav_location())
        .map(|(_, line, col)| kode_lsp::Utf8Position::new(line.saturating_sub(1) as usize, col.saturating_sub(1) as usize));
    match cursor {
        Some(pos) => match state.lsp_bridge.accept_completion_at_cursor(
            &source,
            version,
            pos,
            state.ime_composing,
            CompletionEditMode::Insert,
        ) {
            Ok(plan) => {
                super::reduce::with_controller(state, |c| {
                    c.apply_lsp_completion_plan(
                        plan.transaction.document_version,
                        plan.primary_edit.as_ref(),
                        &plan.additional_edits,
                        &plan.transaction.edits,
                    )
                })?;
            }
            Err(_) => {
                state.shell.notice = Some(tr("dialog-lsp-completion-suppressed"));
            }
        },
        None => match state.lsp_bridge.accept_completion(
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
        },
    }
    Ok(())
}

/// Dispatches a Branch Rebase request routed from `CommitE2Msg::BranchRebase`.
pub(crate) fn dispatch_branch_rebase(state: &mut WorkbenchState, ref_id: u64) -> Result<(), String> {
    git_branch::reduce_branch_rebase(state, ref_id)
}

fn reduce_commit_discard_file(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    let Some(path) = lookup_interned(state, path_id) else {
        return Ok(());
    };
    state.shell.commit_drawers.pending_discard_path = Some(path.clone());
    state.shell.notice = Some(format!(
        "Confirm discarding '{path}' in the Commit panel (backup will be kept)" // I18N-ALLOW: pending Gate 4 shared FTL key
    ));
    Ok(())
}

/// Syncs the Wave 9 LSP staleness fence with the active document path and buffer revision.
pub(super) fn sync_lsp_active_doc(state: &mut WorkbenchState) {
    let (info, triggers) = state.controller.try_borrow().ok()
        .map(|c| (c.active_display_path().zip(c.active_document_identity()), c.lsp_server_triggers()))
        .unwrap_or((None, (Vec::new(), Vec::new())));
    if !triggers.0.is_empty() || !triggers.1.is_empty() {
        state.lsp_bridge.set_server_triggers(triggers.0, triggers.1);
    }
    if let Some((path, (view, rev))) = info {
        let generation = state.lsp_bridge.pointer_hover_gen();
        let had_hover = state.lsp_bridge.pointer_hover().is_some();
        state.lsp_bridge.on_document_changed(path, rev, view.raw());
        if generation != state.lsp_bridge.pointer_hover_gen() && had_hover {
            state.pending_commands.push(PlatformCommand::SetCursor {
                window: state.window_id, cursor: kpui::prelude::CursorIcon::Text,
            });
        }
    } else if state.lsp_bridge.pointer_hover().is_some() {
        crate::workbench_app::input::diff_lsp_events::async_navigation::clear_hover(state);
    }
}
fn lookup_interned(state: &WorkbenchState, path_id: u64) -> Option<String> {
    state.paths.try_borrow().ok().and_then(|p| p.get(path_id).map(str::to_owned)).filter(|s| !s.trim().is_empty())
}
