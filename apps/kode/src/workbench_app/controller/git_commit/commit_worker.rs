// @author kongweiguang
#![deny(unsafe_code)]

//! Shared verified-commit executor used by both the synchronous and background commit paths.
//!
//! Keeping the subprocess-heavy commit + oid-bound push logic here lets the UI thread call the
//! synchronous variant in tests while production runs the exact same code on a worker thread.

use kode_git::{
    CommitMode, GitObjectId, PushOutcome, commit_checked_with_hooks, push_commit_oid,
    resolve_default_push_target,
};

use super::{CommitExecution, CommitPushMode};
use crate::workbench_app::git::CommitJobResult;

/// Runs the full verified commit (+ optional oid-bound push) against a repository handle.
///
/// Shared by the synchronous path and the background commit worker so both apply identical
/// preflight verification, hook policy, and pre-commit push-target capture semantics.
pub(super) fn execute_commit_against(
    repo: &kode_git::GitCliRepo,
    reviewed: &kode_git::CommitPreflightSnapshot,
    message: &str,
    mode: CommitMode,
    push_mode: CommitPushMode,
    allow_hooks: bool,
    branch_label: &str,
) -> Result<CommitExecution, String> {
    // Capture intended remote/branch BEFORE running `git commit` so post-commit drift cannot retarget push.
    let planned_push_target =
        (push_mode == CommitPushMode::CommitAndPush).then(|| resolve_default_push_target(repo));
    let committed = commit_checked_with_hooks(repo, reviewed, message, mode, allow_hooks)
        .map_err(|error| format!("commit failed: {error}"))?;
    let oid = committed.oid().clone();
    if !committed.auto_push_allowed() {
        let warning = committed
            .warning()
            .unwrap_or("commit state drifted during commit; auto-push paused for review")
            .to_owned();
        return Ok(CommitExecution::HookModified { oid, warning });
    }
    let Some(target_result) = planned_push_target else {
        return Ok(CommitExecution::Committed { oid, pushed: false });
    };
    Ok(push_after_commit_with(
        repo,
        &oid,
        target_result,
        branch_label,
    ))
}

/// Attempts an oid-bound push after a clean verified commit using the pre-captured target.
fn push_after_commit_with(
    repo: &kode_git::GitCliRepo,
    oid: &GitObjectId,
    target_result: Result<(String, String), kode_git::GitError>,
    branch_label: &str,
) -> CommitExecution {
    let (remote, branch) = match target_result {
        Ok(target) => target,
        Err(error) => {
            return CommitExecution::CommittedPushPending {
                oid: oid.clone(),
                remote: "origin".to_owned(),
                branch: branch_label.to_owned(),
                reason: error.to_string(),
                rejected: false,
            };
        }
    };
    match push_commit_oid(repo, oid, &remote, &branch) {
        Ok(PushOutcome::Pushed { .. }) => CommitExecution::Committed {
            oid: oid.clone(),
            pushed: true,
        },
        Ok(PushOutcome::Rejected { reason, .. }) => CommitExecution::CommittedPushPending {
            oid: oid.clone(),
            remote,
            branch,
            reason,
            rejected: true,
        },
        Ok(PushOutcome::Failed { reason, .. }) => CommitExecution::CommittedPushPending {
            oid: oid.clone(),
            remote,
            branch,
            reason,
            rejected: false,
        },
        Err(error) => CommitExecution::CommittedPushPending {
            oid: oid.clone(),
            remote,
            branch,
            reason: error.to_string(),
            rejected: false,
        },
        _ => CommitExecution::CommittedPushPending {
            oid: oid.clone(),
            remote,
            branch,
            reason: "push returned an unknown outcome".to_owned(),
            rejected: false,
        },
    }
}

/// Converts a worker `CommitExecution` into the UI-thread-safe job result.
pub(super) fn to_job_result(execution: CommitExecution) -> CommitJobResult {
    match execution {
        CommitExecution::Committed { oid, pushed } => CommitJobResult::Committed {
            oid: oid.as_str().to_owned(),
            pushed,
        },
        CommitExecution::HookModified { oid, warning } => CommitJobResult::HookModified {
            oid: oid.as_str().to_owned(),
            warning,
        },
        CommitExecution::CommittedPushPending {
            oid,
            remote,
            branch,
            reason,
            rejected,
        } => CommitJobResult::CommittedPushPending {
            oid: oid.as_str().to_owned(),
            remote,
            branch,
            reason,
            rejected,
        },
    }
}
