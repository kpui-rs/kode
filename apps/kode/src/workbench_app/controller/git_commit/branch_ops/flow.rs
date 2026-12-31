// @author kongweiguang

//! Reducer handlers for tracked branch checkout, create, fetch, update, push, and prompts.

use kode_core::i18n::ArgValue;
use kode_git::commit_flow::validate_branch_name;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind};

use super::types::{BranchOpKind, BranchOpSnapshot, BranchRetry};
use super::ui::BranchFlowErrorUi;

/// Resolves one interned path identifier for branch targets.
fn lookup_path(state: &WorkbenchState, id: u64) -> Result<String, String> {
    state
        .paths
        .try_borrow()
        .map_err(|_| "path interner is already borrowed".to_owned())?
        .get(id)
        .map(str::to_owned)
        .filter(|path| !path.trim().is_empty())
        .ok_or_else(|| tr("git-err-empty-path"))
}

/// Borrows the controller mutably with a stable reducer error message.
fn with_controller<T>(
    state: &mut WorkbenchState,
    run: impl FnOnce(&mut KodeWorkbench) -> T,
) -> Result<T, String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    Ok(run(&mut controller))
}

/// Returns the controller's live active-op snapshot for immediate duplicate-click guards.
fn controller_active(state: &WorkbenchState) -> Option<BranchOpSnapshot> {
    state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.git_log().active_branch_op_snapshot())
}

/// Reports whether any branch operation is already in flight.
fn branch_busy(state: &WorkbenchState) -> bool {
    state.shell.branch_flow.is_busy() || controller_active(state).is_some()
}

/// Mirrors the freshly started active snapshot into shell UI without waiting for a wake event.
fn mirror_active(state: &mut WorkbenchState) {
    state.shell.branch_flow.active = controller_active(state);
}

/// Records the localized busy notice when another branch operation is already active.
fn busy_notice(state: &mut WorkbenchState) {
    let op = state
        .shell
        .branch_flow
        .active
        .as_ref()
        .map(|active| active.kind.label())
        .or_else(|| controller_active(state).map(|active| active.kind.label()))
        .unwrap_or_default();
    state.shell.notice = Some(tr_args(
        "git-op-already-running",
        &[("op", ArgValue::Str(&op))],
    ));
}

/// Sets both the global notice, popup error block, and toast for a failed branch operation start.
fn record_start_failure(state: &mut WorkbenchState, message: String, retry: Option<BranchRetry>) {
    state.shell.notifications.push_bridged_notice_with_key(
        crate::workbench_app::services::notifications::ToastSeverity::Error,
        &message,
        "git-branches",
        Some(crate::workbench_app::services::notifications::GIT_BG_PROGRESS_KEY),
        crate::workbench_app::messages::feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(message.clone());
    state.shell.branch_flow.error = Some(BranchFlowErrorUi { message, retry });
}

/// Starts the background preflight/checkout flow for one interned branch target.
pub(crate) fn reduce_checkout_branch(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    if branch_busy(state) {
        busy_notice(state);
        return Ok(());
    }
    let target = lookup_path(state, id)?;
    state.shell.branch_flow.clear_prompt_and_error();
    state.shell.new_branch_error = None;
    let label = BranchOpKind::Checkout.label();
    match with_controller(state, |controller| controller.begin_checkout_flow(&target))? {
        Ok(()) => {
            mirror_active(state);
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(error) => {
            let retry = Some(BranchRetry::Checkout {
                target: target.clone(),
            });
            record_start_failure(state, error, retry);
        }
    }
    Ok(())
}

/// Starts the fast-forward-only update flow from the Branch popup or shortcut.
pub(crate) fn reduce_update_project(state: &mut WorkbenchState) -> Result<(), String> {
    if branch_busy(state) {
        busy_notice(state);
        return Ok(());
    }
    state.shell.close_popup();
    state.shell.branch_flow.clear_prompt_and_error();
    state.shell.update_prompt = None;
    let label = BranchOpKind::Update.label();
    match with_controller(state, |controller| controller.begin_update_flow())? {
        Ok(()) => {
            mirror_active(state);
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(error) => record_start_failure(state, error, Some(BranchRetry::Update)),
    }
    Ok(())
}

/// Starts a tracked `git fetch --prune` flow targeting the currently active repository.
pub(crate) fn reduce_fetch_active_repo(state: &mut WorkbenchState) -> Result<(), String> {
    if branch_busy(state) {
        busy_notice(state);
        return Ok(());
    }
    state.shell.branch_flow.clear_prompt_and_error();
    let label = BranchOpKind::Fetch.label();
    match with_controller(state, |controller| controller.begin_fetch_flow())? {
        Ok(()) => {
            mirror_active(state);
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(error) => record_start_failure(state, error, Some(BranchRetry::Fetch)),
    }
    Ok(())
}

/// Opens the push preview or confirms the exact previewed OID depending on live state.
pub(crate) fn reduce_push_current(state: &mut WorkbenchState) -> Result<(), String> {
    if branch_busy(state) {
        busy_notice(state);
        return Ok(());
    }
    if state.shell.push_preview_open {
        let Some(plan) = state.shell.branch_flow.push_plan.clone() else {
            let message = "push preview is stale; reopen it".to_owned(); // I18N-ALLOW: pending shared FTL key
            record_start_failure(state, message, Some(BranchRetry::PushPreview));
            return Ok(());
        };
        if plan.preview.commits.is_empty() {
            state.shell.notice = Some(tr("common-push-preview-empty"));
            return Ok(());
        }
        state.shell.branch_flow.error = None;
        let count = plan.preview.commits.len();
        match with_controller(state, |controller| {
            controller.begin_push_confirm_flow(plan.confirm.clone())
        })? {
            Ok(()) => {
                mirror_active(state);
                state.shell.notice = Some(tr_args(
                    "git-push-bg",
                    &[("count", ArgValue::Int(count as i64))],
                ));
            }
            Err(error) => {
                let retry = Some(BranchRetry::PushConfirm(plan.confirm.clone()));
                record_start_failure(state, error, retry);
            }
        }
        return Ok(());
    }
    state.shell.close_popup();
    state.shell.branch_flow.clear_prompt_and_error();
    let label = BranchOpKind::PushPreview.label();
    match with_controller(state, |controller| controller.begin_push_preview_flow())? {
        Ok(()) => {
            mirror_active(state);
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(error) => record_start_failure(state, error, Some(BranchRetry::PushPreview)),
    }
    Ok(())
}

/// Focuses the live branch filter input inside the Branch popup.
pub(crate) fn reduce_focus_branch_filter(state: &mut WorkbenchState) -> Result<(), String> {
    if state.shell.open_popup != Some(PopupKind::Branch) {
        if !state.shell.focus_overlay_open {
            state.shell.focus_origin = Some(
                crate::workbench_app::input::focus::capture_shell_focus(&state.shell),
            );
            state.shell.focus_overlay_open = true;
        }
        if !matches!(
            state.shell.active_input,
            ActiveInput::BranchFilter | ActiveInput::NewBranch
        ) {
            state.shell.w6.branch_prev_input = Some(state.shell.active_input);
        }
    }
    state.shell.open_popup = Some(PopupKind::Branch);
    state.shell.active_input = ActiveInput::BranchFilter;
    Ok(())
}

/// Toggles the inline create-branch form while keeping pending base state consistent.
pub(crate) fn reduce_toggle_new_branch_input(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.new_branch_open = !state.shell.new_branch_open;
    state.shell.new_branch_error = None;
    if !state.shell.new_branch_open {
        state.shell.w6.pending_branch_base = None;
        state.shell.w6.pending_branch_base_repo = None;
    }
    state.shell.active_input = if state.shell.new_branch_open {
        ActiveInput::NewBranch
    } else {
        ActiveInput::BranchFilter
    };
    Ok(())
}

/// Toggles whether a newly created branch is checked out immediately.
pub(crate) fn reduce_toggle_new_branch_checkout(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.new_branch_checkout = !state.shell.new_branch_checkout;
    Ok(())
}

/// Validates and dispatches background creation of the inline new branch.
pub(crate) fn reduce_confirm_new_branch(state: &mut WorkbenchState) -> Result<(), String> {
    if branch_busy(state) {
        busy_notice(state);
        return Ok(());
    }
    let name = state.shell.new_branch_name.clone();
    let trimmed = name.trim();
    if let Err(issue) = validate_branch_name(trimmed) {
        state.shell.new_branch_error = Some(issue.detail().to_owned());
        return Ok(());
    }
    let checkout = state.shell.new_branch_checkout;
    let base_oid = state
        .shell
        .w6
        .pending_branch_base
        .as_ref()
        .map(|(oid, _)| oid.clone());
    let base_repo = state.shell.w6.pending_branch_base_repo.clone();
    state.shell.new_branch_error = None;
    let label = BranchOpKind::Create.label();
    match with_controller(state, |controller| {
        controller.begin_create_branch_flow_in_repo(
            base_repo,
            trimmed,
            base_oid.as_deref(),
            checkout,
        )
    })? {
        Ok(()) => {
            mirror_active(state);
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(error) => {
            state.shell.new_branch_error = Some(error);
        }
    }
    Ok(())
}

/// Contextual cancel: closes a checkout prompt, cancels a safe in-flight stage, or closes the form.
pub(crate) fn reduce_cancel_new_branch(state: &mut WorkbenchState) -> Result<(), String> {
    if state.shell.branch_flow.prompt.take().is_some() {
        state.shell.branch_flow.error = None;
        return Ok(());
    }
    if branch_busy(state) {
        let cancelled = with_controller(state, |controller| controller.cancel_branch_operation())?;
        if cancelled {
            state.shell.notice = Some(tr("git-commit-cancel"));
        } else {
            busy_notice(state);
        }
        return Ok(());
    }
    state.shell.new_branch_open = false;
    state.shell.new_branch_error = None;
    state.shell.w6.pending_branch_base = None;
    state.shell.w6.pending_branch_base_repo = None;
    state.shell.active_input = ActiveInput::BranchFilter;
    Ok(())
}

/// Intercepts `CommitSelected` while the smart-checkout prompt awaits "Commit First".
pub(crate) fn consume_commit_first_choice(state: &mut WorkbenchState) -> Result<bool, String> {
    let Some(prompt) = state.shell.branch_flow.prompt.take() else {
        return Ok(false);
    };
    let target = prompt.target_ref;
    let name = prompt.target_name;
    state.shell.branch_flow.error = None;
    state.shell.branch_flow.pending_after_commit = Some(target);
    state.shell.close_popup();
    state.shell.activate_panel(PanelId::Commit);
    state.shell.active_input = ActiveInput::Commit;
    state.shell.notice = Some(format!(
        "Commit your changes to continue switching to {name}" // I18N-ALLOW: pending shared FTL key
    ));
    Ok(true)
}

/// Intercepts `PromptStageDiskOnly` while the prompt awaits "Stash & Switch".
pub(crate) fn consume_stash_switch_choice(state: &mut WorkbenchState) -> Result<bool, String> {
    let Some(prompt) = state.shell.branch_flow.prompt.take() else {
        return Ok(false);
    };
    if !prompt.can_stash {
        state.shell.branch_flow.prompt = Some(prompt);
        state.shell.notice = Some(tr("git-checkout-dirty"));
        return Ok(true);
    }
    let stash_message = tr_args(
        "git-branch-smart-checkout-msg",
        &[("branch", ArgValue::Str(&prompt.target_name))],
    );
    state.shell.branch_flow.error = None;
    let label = BranchOpKind::StashSwitch.label();
    match with_controller(state, |controller| {
        controller.begin_stash_switch_flow(&prompt.target_ref, &stash_message)
    })? {
        Ok(()) => {
            mirror_active(state);
            state.shell.close_popup();
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(error) => {
            let retry = Some(BranchRetry::StashSwitch {
                target: prompt.target_ref.clone(),
                stash_message,
            });
            state.shell.branch_flow.prompt = Some(prompt);
            record_start_failure(state, error, retry);
        }
    }
    Ok(true)
}

/// Retries the last branch operation error when present; otherwise leaves commit retry untouched.
pub(crate) fn retry_branch_operation(state: &mut WorkbenchState) -> Result<bool, String> {
    let Some(error) = state.shell.branch_flow.error.clone() else {
        return Ok(false);
    };
    let Some(retry) = error.retry else {
        return Ok(false);
    };
    if branch_busy(state) {
        busy_notice(state);
        return Ok(true);
    }
    state.shell.branch_flow.error = None;
    let label = match &retry {
        BranchRetry::Checkout { .. } => BranchOpKind::Checkout.label(),
        BranchRetry::StashSwitch { .. } => BranchOpKind::StashSwitch.label(),
        BranchRetry::Create { .. } => BranchOpKind::Create.label(),
        BranchRetry::Fetch => BranchOpKind::Fetch.label(),
        BranchRetry::Update => BranchOpKind::Update.label(),
        BranchRetry::PushPreview => BranchOpKind::PushPreview.label(),
        BranchRetry::PushConfirm(_) => BranchOpKind::Push.label(),
    };
    match with_controller(state, |controller| {
        controller.begin_branch_retry_flow(&retry)
    })? {
        Ok(()) => {
            mirror_active(state);
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(message) => {
            record_start_failure(state, message, Some(retry));
        }
    }
    Ok(true)
}

/// Dismisses a branch flow error; returns `false` when no branch error was present.
pub(crate) fn dismiss_branch_error(state: &mut WorkbenchState) -> bool {
    if state.shell.branch_flow.error.take().is_some() {
        state.shell.branch_flow.push_plan = None;
        true
    } else {
        false
    }
}
