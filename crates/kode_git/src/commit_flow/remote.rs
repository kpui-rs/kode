// @author kongweiguang

//! OID-bound pushes (never auto-force-pushing) and fast-forward-only project updates.

use crate::git::command::{args, checked, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId};

/// Structured result of pushing one exact commit OID to a remote branch.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// The exact commit OID was accepted by the remote ref.
    Pushed {
        oid: GitObjectId,
        remote: String,
        branch: String,
    },
    /// The remote rejected the push (for example non-fast-forward or remote hook); never forced.
    Rejected {
        oid: GitObjectId,
        remote: String,
        branch: String,
        reason: String,
    },
    /// Push failed due to network, auth, or remote configuration; retry with the same OID.
    Failed {
        oid: GitObjectId,
        remote: String,
        branch: String,
        reason: String,
    },
}

impl PushOutcome {
    /// Returns the commit OID bound to this push attempt.
    #[must_use]
    pub const fn oid(&self) -> &GitObjectId {
        match self {
            Self::Pushed { oid, .. } | Self::Rejected { oid, .. } | Self::Failed { oid, .. } => oid,
        }
    }
}

/// Structured result of `git pull --ff-only`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// Local branch already contained upstream commits.
    AlreadyUpToDate,
    /// Local branch fast-forwarded cleanly.
    FastForwarded { from: GitObjectId, to: GitObjectId },
    /// Local and upstream histories diverged; UI should offer Rebase / Merge / Cancel.
    Diverged { message: String },
    /// Current branch has no configured upstream tracking branch.
    NoUpstream { message: String },
    /// Pull failed for another reason (network, auth, local uncommitted conflicts).
    Failed { message: String },
}

/// Resolves the default `(remote, branch)` pair for pushing the current branch.
pub fn resolve_default_push_target(repo: &GitCliRepo) -> Result<(String, String), GitError> {
    let upstream = run(
        repo.worktree_dir(),
        &args(&[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ]),
        None,
        None,
        "rev-parse upstream",
    )?;
    if upstream.status.success() {
        let full = single_line(&upstream.stdout, "rev-parse upstream")?;
        if let Some((remote, branch)) = full.split_once('/') {
            return Ok((remote.to_owned(), branch.to_owned()));
        }
    }
    let branch = super::commit::read_symbolic_head(repo)?
        .and_then(|full| full.strip_prefix("refs/heads/").map(str::to_owned))
        .ok_or_else(|| GitError::CommandFailed {
            command: "git push",
            status: None,
            stderr: "HEAD is detached; cannot resolve a target branch".to_owned(),
        })?;
    let remotes = checked(
        repo.worktree_dir(),
        &args(&["remote"]),
        None,
        None,
        "git remote",
    )?;
    let remote = String::from_utf8_lossy(&remotes)
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(str::trim)
        .map(str::to_owned)
        .ok_or_else(|| GitError::CommandFailed {
            command: "git push",
            status: None,
            stderr: "no Git remote is configured".to_owned(),
        })?;
    Ok((remote, branch))
}

/// Pushes the exact `expected_oid` to `remote/refs/heads/<branch>` without force flags.
pub fn push_commit_oid(
    repo: &GitCliRepo,
    expected_oid: &GitObjectId,
    remote: &str,
    branch: &str,
) -> Result<PushOutcome, GitError> {
    let remote = remote.trim();
    let short_branch = branch
        .trim()
        .strip_prefix("refs/heads/")
        .unwrap_or_else(|| branch.trim());
    if remote.is_empty()
        || remote.starts_with('-')
        || short_branch.is_empty()
        || short_branch.starts_with('-')
    {
        return Err(GitError::CommandFailed {
            command: "git push",
            status: None,
            stderr: "invalid push remote or branch name".to_owned(),
        });
    }
    let obj_type = checked(
        repo.worktree_dir(),
        &args(&["cat-file", "-t", expected_oid.as_str()]),
        None,
        None,
        "git cat-file -t",
    )?;
    if single_line(&obj_type, "git cat-file -t")? != "commit" {
        return Err(GitError::CommandFailed {
            command: "git push",
            status: None,
            stderr: format!("object {} is not a commit", expected_oid.as_str()),
        });
    }

    let refspec = format!("{}:refs/heads/{short_branch}", expected_oid.as_str());
    let output = run(
        repo.worktree_dir(),
        &args(&["push", "--", remote, &refspec]),
        None,
        None,
        "git push",
    )?;
    if output.status.success() {
        return Ok(PushOutcome::Pushed {
            oid: expected_oid.clone(),
            remote: remote.to_owned(),
            branch: short_branch.to_owned(),
        });
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("non-fast-forward")
        || lower.contains("[rejected]")
        || lower.contains("fetch first")
        || lower.contains("tip of your current branch is behind")
        || lower.contains("updates were rejected")
    {
        Ok(PushOutcome::Rejected {
            oid: expected_oid.clone(),
            remote: remote.to_owned(),
            branch: short_branch.to_owned(),
            reason: stderr,
        })
    } else {
        Ok(PushOutcome::Failed {
            oid: expected_oid.clone(),
            remote: remote.to_owned(),
            branch: short_branch.to_owned(),
            reason: stderr,
        })
    }
}

/// Runs `git pull --ff-only` and classifies divergence or missing upstream explicitly.
pub fn update_project(repo: &GitCliRepo) -> Result<UpdateOutcome, GitError> {
    let head_before = repo.head_oid()?;
    let output = run(
        repo.worktree_dir(),
        &args(&["pull", "--ff-only"]),
        None,
        None,
        "git pull --ff-only",
    )?;
    if output.status.success() {
        let head_after = repo.head_oid()?;
        return match (head_before, head_after) {
            (Some(from), Some(to)) if from != to => Ok(UpdateOutcome::FastForwarded { from, to }),
            _ => Ok(UpdateOutcome::AlreadyUpToDate),
        };
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("no tracking information")
        || lower.contains("no upstream")
        || lower.contains("there is no tracking")
    {
        Ok(UpdateOutcome::NoUpstream { message: stderr })
    } else if lower.contains("not possible to fast-forward")
        || lower.contains("diverging branches")
        || lower.contains("divergent branches")
    {
        Ok(UpdateOutcome::Diverged { message: stderr })
    } else {
        Ok(UpdateOutcome::Failed { message: stderr })
    }
}
