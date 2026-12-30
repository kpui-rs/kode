// @author kongweiguang
#![deny(unsafe_code)]

//! Applies a background-committed result to shell state on the UI thread.

use kode_core::i18n::ArgValue;

use super::quick_ops::AmendDraftState;
use crate::workbench_app::git::{CommitJobOutcome, CommitJobResult};
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PendingPushRetry;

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
    match outcome.result {
        Ok(CommitJobResult::Committed { oid, pushed }) => {
            let short = oid.get(..7).unwrap_or(oid.as_str()).to_owned();
            clear_active_repo_draft(state);
            state.shell.commit_composer.clear_after_commit(&message);
            state.shell.commit_message.clear();
            state.shell.commit_amend = false;
            state.amend_draft = AmendDraftState::default();
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = None;
            state.shell.notice = Some(if pushed {
                tr_args(
                    "git-committed-and-pushed",
                    &[("short", ArgValue::Str(&short))],
                )
            } else {
                tr_args("git-committed", &[("short", ArgValue::Str(&short))])
            });
        }
        Ok(CommitJobResult::HookModified { oid, warning }) => {
            let short = oid.get(..7).unwrap_or(oid.as_str()).to_owned();
            clear_active_repo_draft(state);
            state.shell.commit_composer.clear_after_commit(&message);
            state.shell.commit_message.clear();
            state.shell.commit_amend = false;
            state.amend_draft = AmendDraftState::default();
            state.shell.pending_push_retry = None;
            state.shell.commit_warning = Some(warning);
            state.shell.notice = Some(tr_args(
                "git-committed-hook",
                &[("short", ArgValue::Str(&short))],
            ));
        }
        Ok(CommitJobResult::CommittedPushPending {
            oid,
            remote,
            branch,
            reason,
            rejected,
        }) => {
            let short = oid.get(..7).unwrap_or(oid.as_str()).to_owned();
            clear_active_repo_draft(state);
            state.shell.commit_composer.clear_after_commit(&message);
            state.shell.commit_message.clear();
            state.shell.commit_amend = false;
            state.amend_draft = AmendDraftState::default();
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = Some(PendingPushRetry {
                oid,
                remote,
                branch,
                reason: reason.clone(),
                rejected,
            });
            state.shell.notice = Some(tr_args(
                "git-committed-push-failed",
                &[
                    ("short", ArgValue::Str(&short)),
                    ("reason", ArgValue::Str(&reason)),
                ],
            ));
        }
        Err(error) => {
            // Preserve the draft so the user can retry; surface the Git error separately.
            state.shell.notice = Some(error);
        }
    }
    crate::workbench_app::emit::project::commit::actions::refresh_undo_snapshot(state);
}

fn clear_active_repo_draft(state: &mut WorkbenchState) {
    if let Some(root) = state.shell.branch_flow.w23.active_draft_repo.clone() {
        state.shell.branch_flow.w23.drafts.clear(&root);
    }
}
