// @author kongweiguang
#![deny(unsafe_code)]

//! Applies a background-committed result to shell state on the UI thread.

use kode_core::i18n::ArgValue;

use super::quick_ops::AmendDraftState;
use crate::workbench_app::emit::editor::gutter_diff::{GutterAsyncState, ensure_head_blob_requested};
use crate::workbench_app::git::{CommitJobOutcome, CommitJobResult};
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::feedback::current_epoch_ms;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::PendingPushRetry;

/// Extracts the trimmed first non-empty line (subject) from a commit message.
#[must_use]
pub(crate) fn commit_subject(message: &str) -> &str {
    message.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
}

/// Formats the post-commit status message including the subject line when available.
#[must_use]
pub(crate) fn format_committed_notice(short: &str, message: &str, pushed: bool) -> String {
    let subject = commit_subject(message);
    if subject.is_empty() {
        let key = if pushed { "git-committed-and-pushed" } else { "git-committed" };
        tr_args(key, &[("short", ArgValue::Str(short))])
    } else {
        let key = if pushed {
            "git-committed-and-pushed-subject"
        } else {
            "git-committed-subject"
        };
        tr_args(
            key,
            &[("short", ArgValue::Str(short)), ("subject", ArgValue::Str(subject))],
        )
    }
}

/// Emits a structured Git toast notification and mirrors the message into `shell.notice`.
pub(crate) fn push_commit_toast(
    state: &mut WorkbenchState,
    severity: ToastSeverity,
    message: &str,
) {
    state.shell.notifications.push_bridged_notice(
        severity,
        message,
        "Git",
        current_epoch_ms(),
    );
    state.shell.notice = Some(message.to_owned());
}

/// Invalidates the cached HEAD blob so the active editor gutter diff re-fetches immediately.
pub(crate) fn invalidate_and_refresh_editor_gutter(state: &mut WorkbenchState) {
    state.shell.w6.git_gutter = None;
    state.shell.w6.git_gutter_path = None;
    state.shell.w6.git_gutter_sync = GutterAsyncState::default();
    let wake = state.controller.try_borrow().ok().and_then(|c| c.wake_handle());
    ensure_head_blob_requested(state, wake);
}

/// Polls the controller for a completed background commit and, if present, applies it.
///
/// Returns whether a completion was applied so the caller can request a repaint.
pub(crate) fn apply_pending_commit(state: &mut WorkbenchState) -> bool {
    let outcome = state
        .controller
        .try_borrow_mut()
        .ok()
        .and_then(|mut controller| controller.poll_commit_completion());
    match outcome {
        Some(outcome) => {
            apply_commit_completion(state, outcome);
            true
        }
        None => false,
    }
}

/// Applies a completed background commit to the shell state (composer, notices, retry banner).
pub(crate) fn apply_commit_completion(state: &mut WorkbenchState, outcome: CommitJobOutcome) {
    let message = outcome.message;
    let was_amend = state.shell.commit_amend;
    let cmd_summary = crate::workbench_app::controller::git_log::console_log::format_commit_command_summary(&message, was_amend);
    let succeeded = outcome.result.is_ok();
    let (console_exit, console_out) = match outcome.result {
        Ok(CommitJobResult::Committed { oid, pushed }) => {
            let short = oid.get(..7).unwrap_or(oid.as_str()).to_owned();
            clear_commit_draft_state(state, &message);
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = None;
            let notice = format_committed_notice(&short, &message, pushed);
            push_commit_toast(state, ToastSeverity::Success, &notice);
            (Some(0), if pushed { format!("{short} (pushed)") } else { short })
        }
        Ok(CommitJobResult::HookModified { oid, warning }) => {
            let short = oid.get(..7).unwrap_or(oid.as_str()).to_owned();
            clear_commit_draft_state(state, &message);
            state.shell.pending_push_retry = None;
            state.shell.commit_warning = Some(warning.clone());
            let notice = tr_args("git-committed-hook", &[("short", ArgValue::Str(&short))]);
            push_commit_toast(state, ToastSeverity::Warning, &notice);
            (Some(0), warning)
        }
        Ok(CommitJobResult::CommittedPushPending {
            oid,
            remote,
            branch,
            reason,
            rejected,
        }) => {
            let short = oid.get(..7).unwrap_or(oid.as_str()).to_owned();
            clear_commit_draft_state(state, &message);
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = Some(PendingPushRetry {
                oid,
                remote,
                branch,
                reason: reason.clone(),
                rejected,
            });
            let notice = tr_args(
                "git-committed-push-failed",
                &[("short", ArgValue::Str(&short)), ("reason", ArgValue::Str(&reason))],
            );
            push_commit_toast(state, ToastSeverity::Warning, &notice);
            (Some(1), reason)
        }
        Err(error) => {
            // Preserve the draft so the user can retry; surface the Git error separately.
            push_commit_toast(state, ToastSeverity::Error, &error);
            (Some(1), error)
        }
    };
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.git_log_mut().record_git_console_now(&cmd_summary, console_exit, &console_out);
        if succeeded {
            controller.refresh_git_state();
        }
    }
    if succeeded {
        let _ = crate::workbench_app::controller::git_multi_repo::sync_git_multi_ui(state);
        invalidate_and_refresh_editor_gutter(state);
    }
    crate::workbench_app::emit::project::commit::actions::refresh_undo_snapshot(state);
}

fn clear_commit_draft_state(state: &mut WorkbenchState, message: &str) {
    clear_active_repo_draft(state);
    state.shell.commit_composer.clear_after_commit(message);
    state.shell.commit_message.clear();
    state.shell.commit_amend = false;
    state.amend_draft = AmendDraftState::default();
    state.shell.commit_drawers.recent_commits.clear();
}

fn clear_active_repo_draft(state: &mut WorkbenchState) {
    if let Some(root) = state.shell.branch_flow.w23.active_draft_repo.clone() {
        state.shell.branch_flow.w23.drafts.clear(&root);
    }
}
