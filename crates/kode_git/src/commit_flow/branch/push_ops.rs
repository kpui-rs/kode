// @author kongweiguang

//! OID-bound branch push with optional first-push upstream setup and never any force flag.

use crate::git::command::{args, checked, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId};
use crate::redact::redact_text;

use super::super::commit::read_symbolic_head;
use super::push_preview::parse_oid_hex;

/// Outcome of pushing one exact commit OID to a remote branch without force.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushBranchOutcome {
    /// The exact commit OID was accepted by the remote ref.
    Pushed {
        /// The pushed commit OID.
        oid: GitObjectId,
        /// Target remote name.
        remote: String,
        /// Target remote branch short name.
        branch: String,
        /// Whether upstream configuration was requested for the local branch.
        set_upstream: bool,
        /// Whether upstream configuration succeeded after the push.
        upstream_configured: bool,
    },
    /// The remote rejected the push (non-fast-forward, hook, or policy); never forced.
    Rejected {
        /// The commit OID bound to this attempt.
        oid: GitObjectId,
        /// Target remote name.
        remote: String,
        /// Target remote branch short name.
        branch: String,
        /// Redacted, useful Git stderr lines.
        reason: String,
    },
    /// Push failed due to network, auth, or remote configuration.
    Failed {
        /// The commit OID bound to this attempt.
        oid: GitObjectId,
        /// Target remote name.
        remote: String,
        /// Target remote branch short name.
        branch: String,
        /// Redacted, useful Git stderr lines.
        reason: String,
    },
}

impl PushBranchOutcome {
    /// Returns the commit OID bound to this push attempt.
    #[must_use]
    pub const fn oid(&self) -> &GitObjectId {
        match self {
            Self::Pushed { oid, .. } | Self::Rejected { oid, .. } | Self::Failed { oid, .. } => oid,
        }
    }
}

/// Pushes the exact previewed commit OID to `remote/refs/heads/<remote_branch>` without force.
///
/// Fails with a stale-preview error when `HEAD` or the current branch changed after preview so a
/// newer commit can never be pushed accidentally. Only after the exact OID is accepted may
/// `git branch --set-upstream-to` configure `-u` for the local branch.
#[allow(
    clippy::too_many_lines,
    reason = "One exact-OID push transaction keeps revalidation, push, and upstream setup atomic"
)]
pub fn push_branch_checked(
    repo: &GitCliRepo,
    expected_oid_hex: &str,
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
    set_upstream: bool,
) -> Result<PushBranchOutcome, GitError> {
    let remote = remote.trim();
    let local_branch = local_branch.trim();
    let remote_branch = remote_branch
        .trim()
        .strip_prefix("refs/heads/")
        .unwrap_or(remote_branch.trim());
    if remote.is_empty()
        || remote.starts_with('-')
        || local_branch.is_empty()
        || local_branch.starts_with('-')
        || remote_branch.is_empty()
        || remote_branch.starts_with('-')
    {
        return Err(push_error("invalid push remote or branch name"));
    }
    let expected_oid = parse_oid_hex(repo, expected_oid_hex)?;
    let symbolic = read_symbolic_head(repo)?;
    let expected_ref = format!("refs/heads/{local_branch}");
    if symbolic.as_deref() != Some(expected_ref.as_str()) {
        return Err(push_error(
            "current branch changed since the push preview; reopen the preview",
        ));
    }
    if repo.head_oid()?.as_ref() != Some(&expected_oid) {
        return Err(push_error(
            "HEAD changed since the push preview; reopen the preview and retry",
        ));
    }
    let object_type = checked(
        repo.worktree_dir(),
        &args(&["cat-file", "-t", expected_oid.as_str()]),
        None,
        None,
        "git cat-file -t",
    )?;
    if single_line(&object_type, "git cat-file -t")? != "commit" {
        return Err(push_error(format!(
            "object {} is not a commit",
            expected_oid.as_str()
        )));
    }
    let refspec = format!("{}:refs/heads/{remote_branch}", expected_oid.as_str());
    let output = run(
        repo.worktree_dir(),
        &args(&["push", "--", remote, &refspec]),
        None,
        None,
        "git push",
    )?;
    if output.status.success() {
        let upstream_configured = if set_upstream {
            configure_upstream(repo, remote, remote_branch, local_branch)
        } else {
            false
        };
        return Ok(PushBranchOutcome::Pushed {
            oid: expected_oid,
            remote: remote.to_owned(),
            branch: remote_branch.to_owned(),
            set_upstream,
            upstream_configured,
        });
    }
    let reason = redact_text(String::from_utf8_lossy(&output.stderr).trim());
    let lower = reason.to_ascii_lowercase();
    let rejected = lower.contains("non-fast-forward")
        || lower.contains("[rejected]")
        || lower.contains("remote rejected")
        || lower.contains("hook declined")
        || lower.contains("fetch first")
        || lower.contains("tip of your current branch is behind")
        || lower.contains("updates were rejected");
    if rejected {
        Ok(PushBranchOutcome::Rejected {
            oid: expected_oid,
            remote: remote.to_owned(),
            branch: remote_branch.to_owned(),
            reason,
        })
    } else {
        Ok(PushBranchOutcome::Failed {
            oid: expected_oid,
            remote: remote.to_owned(),
            branch: remote_branch.to_owned(),
            reason,
        })
    }
}

/// Configures local branch upstream tracking after the first successful push.
fn configure_upstream(
    repo: &GitCliRepo,
    remote: &str,
    remote_branch: &str,
    local_branch: &str,
) -> bool {
    if remote == "." {
        return false;
    }
    let upstream = format!("{remote}/{remote_branch}");
    let set = run(
        repo.worktree_dir(),
        &args(&[
            "branch",
            &format!("--set-upstream-to={upstream}"),
            "--",
            local_branch,
        ]),
        None,
        None,
        "git branch --set-upstream-to",
    );
    if set.is_ok_and(|output| output.status.success()) {
        return true;
    }
    let remote_set = run(
        repo.worktree_dir(),
        &args(&["config", &format!("branch.{local_branch}.remote"), remote]),
        None,
        None,
        "git config branch.remote",
    );
    let merge_set = run(
        repo.worktree_dir(),
        &args(&[
            "config",
            &format!("branch.{local_branch}.merge"),
            &format!("refs/heads/{remote_branch}"),
        ]),
        None,
        None,
        "git config branch.merge",
    );
    remote_set.is_ok_and(|output| output.status.success())
        && merge_set.is_ok_and(|output| output.status.success())
}

/// Constructs a redacted push command failure.
fn push_error(detail: impl Into<String>) -> GitError {
    GitError::CommandFailed {
        command: "git push",
        status: None,
        stderr: redact_text(&detail.into()),
    }
}
