// @author kongweiguang

//! Fast-forward-only updates with exact divergence counts and redacted fetch output.

use crate::git::command::{args, checked, run};
use crate::git::{GitCliRepo, GitError, GitObjectId};
use crate::redact::redact_text;

use super::super::commit::read_symbolic_head;
use super::super::remote::{UpdateOutcome, update_project};

/// Detailed result of an explicit fast-forward-only branch update.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateBranchOutcome {
    /// Local HEAD already contains the upstream tip.
    AlreadyUpToDate,
    /// Local HEAD moved forward to the upstream commit.
    FastForwarded {
        /// Previous HEAD commit OID.
        from: GitObjectId,
        /// New HEAD commit OID.
        to: GitObjectId,
    },
    /// Histories diverged; counts are `(local ahead, local behind)` relative to upstream.
    Diverged {
        /// Commits only on the local branch.
        ahead: u64,
        /// Commits only on the upstream branch.
        behind: u64,
        /// Redacted Git detail including the refusals from `pull --ff-only`.
        detail: String,
    },
    /// Current branch has no configured upstream or HEAD is detached.
    NoUpstream {
        /// Redacted Git detail or detached-HEAD explanation.
        detail: String,
    },
    /// Pull failed for network, auth, hook, or local-change reasons.
    Failed {
        /// Redacted Git detail keeping useful stderr lines.
        detail: String,
    },
}

/// Runs `git fetch --prune` and returns its redacted summary output.
pub fn fetch_prune(repo: &GitCliRepo) -> Result<String, GitError> {
    let output = run(
        repo.worktree_dir(),
        &args(&["fetch", "--prune"]),
        None,
        None,
        "git fetch",
    )?;
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let raw = format!("{stdout}\n{stderr}");
        return Ok(redact_text(raw.trim()));
    }
    Err(GitError::CommandFailed {
        command: "git fetch",
        status: output.status.code(),
        stderr: redact_text(String::from_utf8_lossy(&output.stderr).trim()),
    })
}

/// Runs `git pull --ff-only` and enriches divergence with exact ahead/behind counts.
///
/// Never starts a merge or rebase: a divergence stops with `Diverged` and the worktree/index
/// remain untouched. Redacts embedded URL credentials before surfacing any stderr.
pub fn update_branch_ff_only(repo: &GitCliRepo) -> Result<UpdateBranchOutcome, GitError> {
    if read_symbolic_head(repo)?.is_none() {
        return Ok(UpdateBranchOutcome::NoUpstream {
            detail: "detached HEAD has no upstream tracking branch".to_owned(),
        });
    }
    let outcome = update_project(repo)?;
    Ok(match outcome {
        UpdateOutcome::AlreadyUpToDate => UpdateBranchOutcome::AlreadyUpToDate,
        UpdateOutcome::FastForwarded { from, to } => {
            UpdateBranchOutcome::FastForwarded { from, to }
        }
        UpdateOutcome::Diverged { message } => {
            let (ahead, behind) = ahead_behind_upstream(repo).unwrap_or((0, 0));
            UpdateBranchOutcome::Diverged {
                ahead,
                behind,
                detail: redact_text(&message),
            }
        }
        UpdateOutcome::NoUpstream { message } => UpdateBranchOutcome::NoUpstream {
            detail: redact_text(&message),
        },
        UpdateOutcome::Failed { message } => UpdateBranchOutcome::Failed {
            detail: redact_text(&message),
        },
    })
}

/// Computes `(ahead, behind)` relative to `@{upstream}`; returns `None` when unresolvable.
fn ahead_behind_upstream(repo: &GitCliRepo) -> Option<(u64, u64)> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["rev-list", "--left-right", "--count", "@{upstream}...HEAD"]),
        None,
        None,
        "git rev-list --left-right",
    )
    .ok()?;
    let text = String::from_utf8_lossy(&output);
    let mut parts = text.split_whitespace();
    let behind = parts.next()?.parse::<u64>().ok()?;
    let ahead = parts.next()?.parse::<u64>().ok()?;
    Some((ahead, behind))
}
