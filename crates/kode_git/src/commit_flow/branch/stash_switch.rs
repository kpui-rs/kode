// @author kongweiguang

//! Verified stash-and-switch transaction with automatic restore when the switch fails.

use crate::git::command::{args, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId};
use crate::redact::redact_text;

use super::checkout::{
    checkout_branch, ensure_checkout_allowed, ensure_not_occupied, resolve_checkout_plan,
};
use super::list::{canonical_or_self, list_worktree_branches};

/// Successful stash-and-switch outcome with the exact stash entry kept for recovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashSwitchOutcome {
    oid: GitObjectId,
    stash_selector: Option<String>,
    stash_message: String,
}

impl StashSwitchOutcome {
    /// Returns the commit OID now checked out.
    #[must_use]
    pub const fn oid(&self) -> &GitObjectId {
        &self.oid
    }

    /// Returns the stash selector kept after a successful switch, if anything was stashed.
    #[must_use]
    pub fn stash_selector(&self) -> Option<&str> {
        self.stash_selector.as_deref()
    }

    /// Returns the stash message recorded with the entry.
    #[must_use]
    pub fn stash_message(&self) -> &str {
        &self.stash_message
    }
}

/// Stashes worktree/index/untracked changes, switches branch, and restores on switch failure.
///
/// The stash is intentionally kept after a successful switch so the user can review or pop it.
/// When the switch fails, the freshly created stash is popped back so the worktree returns to
/// its pre-operation state; if restore itself conflicts, the stash entry is preserved and the
/// error names its selector.
pub fn stash_and_switch_branch(
    repo: &GitCliRepo,
    target: &str,
    stash_message: &str,
) -> Result<StashSwitchOutcome, GitError> {
    stash_and_switch_with(repo, target, stash_message, checkout_branch)
}

/// Testable transaction boundary accepting the switch step as a closure.
///
/// Production always passes `checkout_branch`; tests inject a failing switch to prove the
/// freshly created stash is restored without losing worktree changes.
pub(super) fn stash_and_switch_with<F>(
    repo: &GitCliRepo,
    target: &str,
    stash_message: &str,
    switch: F,
) -> Result<StashSwitchOutcome, GitError>
where
    F: FnOnce(&GitCliRepo, &str) -> Result<GitObjectId, GitError>,
{
    let plan = resolve_checkout_plan(repo, target)?;
    ensure_checkout_allowed(repo)?;
    let occupied = list_worktree_branches(repo)?;
    let current_wt = canonical_or_self(repo.worktree_dir());
    ensure_not_occupied(
        &occupied,
        &current_wt,
        &plan.local_full_ref,
        &plan.local_name,
    )?;
    if plan.already_current {
        let oid = repo.head_oid()?.ok_or(GitError::InvalidGitOutput {
            command: "rev-parse HEAD",
        })?;
        return Ok(StashSwitchOutcome {
            oid,
            stash_selector: None,
            stash_message: String::new(),
        });
    }
    let stash_before = latest_stash_oid(repo)?;
    let saved = run_stash_command(
        repo,
        &["stash", "push", "--include-untracked", "-m", stash_message],
        "git stash push",
    )?;
    let stash_after = latest_stash_oid(repo)?;
    let stashed = stash_before != stash_after && stash_after.is_some();
    if !stashed && !saved.to_ascii_lowercase().contains("no local changes") {
        return Err(GitError::CommandFailed {
            command: "git stash push",
            status: None,
            stderr: redact_text(saved.trim()),
        });
    }
    match switch(repo, target) {
        Ok(oid) => Ok(StashSwitchOutcome {
            oid,
            stash_selector: stashed.then(|| "stash@{0}".to_owned()),
            stash_message: stash_message.to_owned(),
        }),
        Err(switch_error) => {
            let original = redact_text(&switch_error.to_string());
            if !stashed {
                return Err(GitError::CommandFailed {
                    command: "git switch",
                    status: None,
                    stderr: original,
                });
            }
            let restored = restore_our_stash(repo, stash_after.as_ref());
            let note = if restored {
                "local changes restored from stash"
            } else {
                "stash entry preserved at stash@{0}; pop it manually after resolving"
            };
            Err(GitError::CommandFailed {
                command: "git switch",
                status: None,
                stderr: format!("{original} ({note})"),
            })
        }
    }
}

/// Restores the stash we just created only when it is still the top stash entry.
fn restore_our_stash(repo: &GitCliRepo, expected: Option<&GitObjectId>) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    let Some(current) = latest_stash_oid(repo).ok().flatten() else {
        return false;
    };
    if &current != expected {
        return false;
    }
    run_stash_command(repo, &["stash", "pop", "stash@{0}"], "git stash pop").is_ok()
}

/// Runs one stash mutation without `GIT_LITERAL_PATHSPECS=1`, which makes Git skip untracked files.
fn run_stash_command(
    repo: &GitCliRepo,
    argv: &[&str],
    command_name: &'static str,
) -> Result<String, GitError> {
    let mut command = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::WorktreeMutating,
        repo,
        false,
        argv,
    )?;
    command.env_remove("GIT_LITERAL_PATHSPECS");
    let output = command.output().map_err(|error| GitError::GitUnavailable {
        message: error.to_string(),
    })?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    Err(GitError::CommandFailed {
        command: command_name,
        status: output.status.code(),
        stderr: redact_text(String::from_utf8_lossy(&output.stderr).trim()),
    })
}

/// Resolves the commit OID currently stored in `refs/stash`, if the stash stack is non-empty.
fn latest_stash_oid(repo: &GitCliRepo) -> Result<Option<GitObjectId>, GitError> {
    let output = run(
        repo.worktree_dir(),
        &args(&["rev-parse", "--verify", "--quiet", "refs/stash"]),
        None,
        None,
        "git rev-parse refs/stash",
    )?;
    if !output.status.success() {
        return Ok(None);
    }
    let hex = single_line(&output.stdout, "git rev-parse refs/stash")?;
    Ok(Some(GitObjectId::parse(hex, repo.object_format())?))
}
