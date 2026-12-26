// @author kongweiguang
#![deny(unsafe_code)]

//! First-class Git Worktree listing, creation, lock/unlock, safe removal, and pruning.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{GitCliRepo, GitError, redact_sensitive_text};

/// One parsed record from `git worktree list --porcelain`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeEntry {
    pub path: PathBuf,
    pub head_oid: String,
    pub branch_ref: Option<String>,
    pub bare: bool,
    pub detached: bool,
    pub locked_reason: Option<String>,
    pub prunable_reason: Option<String>,
    pub is_main: bool,
}

impl WorktreeEntry {
    /// Returns the short branch name (`main`) when attached to `refs/heads/*`.
    #[must_use]
    pub fn short_branch(&self) -> Option<&str> {
        self.branch_ref
            .as_deref()
            .and_then(|r| r.strip_prefix("refs/heads/").or(Some(r)))
    }

    /// Returns the compact directory basename suitable for the topbar `wt: <name>` pill.
    #[must_use]
    pub fn dir_name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("worktree")
    }
}

/// Computes the default sibling worktree path `<parent>/<repo>-<sanitized-branch>`.
#[must_use]
pub fn default_worktree_sibling_path(repo_root: &Path, branch_name: &str) -> PathBuf {
    let repo_name = repo_root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("repo");
    let sanitized: String = branch_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let folder = format!("{repo_name}-{sanitized}");
    match repo_root.parent() {
        Some(parent) => parent.join(folder),
        None => PathBuf::from(folder),
    }
}

/// Parses `git worktree list --porcelain` output without calling `.trim()` on paths.
#[must_use]
pub fn parse_worktree_list_porcelain(raw: &str) -> Vec<WorktreeEntry> {
    let mut entries = Vec::new();
    let mut current: Option<WorktreeEntry> = None;
    for line in raw.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            continue;
        }
        if let Some(path_str) = line.strip_prefix("worktree ") {
            if let Some(prev) = current.take() {
                entries.push(prev);
            }
            let is_main = entries.is_empty();
            current = Some(WorktreeEntry {
                path: PathBuf::from(path_str),
                head_oid: String::new(),
                branch_ref: None,
                bare: false,
                detached: false,
                locked_reason: None,
                prunable_reason: None,
                is_main,
            });
            continue;
        }
        let Some(entry) = current.as_mut() else {
            continue;
        };
        if let Some(oid) = line.strip_prefix("HEAD ") {
            entry.head_oid = oid.to_owned();
        } else if let Some(branch) = line.strip_prefix("branch ") {
            entry.branch_ref = Some(branch.to_owned());
        } else if line == "bare" {
            entry.bare = true;
        } else if line == "detached" {
            entry.detached = true;
        } else if line == "locked" {
            entry.locked_reason = Some(String::new());
        } else if let Some(reason) = line.strip_prefix("locked ") {
            entry.locked_reason = Some(reason.to_owned());
        } else if line == "prunable" {
            entry.prunable_reason = Some(String::new());
        } else if let Some(reason) = line.strip_prefix("prunable ") {
            entry.prunable_reason = Some(reason.to_owned());
        }
    }
    if let Some(entry) = current {
        entries.push(entry);
    }
    entries
}

/// Lists all main and linked worktrees for `repo`.
pub fn list_worktrees(repo: &GitCliRepo) -> Result<Vec<WorktreeEntry>, GitError> {
    let output = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::ReadOnly,
        repo,
        false,
        ["worktree", "list", "--porcelain"],
    )?
    .output()
    .map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "worktree-list",
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    Ok(parse_worktree_list_porcelain(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// Adds a new linked worktree at `target_path`, optionally creating `new_branch`.
pub fn add_worktree(
    repo: &GitCliRepo,
    target_path: &Path,
    branch_or_ref: &str,
    create_branch: bool,
) -> Result<(), GitError> {
    let mut cmd = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::WorktreeMutating,
        repo,
        false,
        ["worktree", "add"],
    )?;
    if create_branch {
        cmd.arg("-b").arg(branch_or_ref).arg(target_path);
    } else {
        cmd.arg(target_path).arg(branch_or_ref);
    }
    let output = cmd.output().map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "worktree-add",
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    Ok(())
}

/// Locks a linked worktree with an optional reason.
pub fn lock_worktree(
    repo: &GitCliRepo,
    target_path: &Path,
    reason: Option<&str>,
) -> Result<(), GitError> {
    let mut cmd = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::WorktreeMutating,
        repo,
        false,
        ["worktree", "lock"],
    )?;
    if let Some(text) = reason {
        cmd.args(["--reason", text]);
    }
    cmd.arg(target_path);
    run_unit_cmd(cmd, "worktree-lock")
}

/// Unlocks a previously locked linked worktree.
pub fn unlock_worktree(repo: &GitCliRepo, target_path: &Path) -> Result<(), GitError> {
    let mut cmd = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::WorktreeMutating,
        repo,
        false,
        ["worktree", "unlock"],
    )?;
    cmd.arg(target_path);
    run_unit_cmd(cmd, "worktree-unlock")
}

/// Removes a linked worktree (`force == false` refuses removal when dirty modifications exist).
pub fn remove_worktree(repo: &GitCliRepo, target_path: &Path, force: bool) -> Result<(), GitError> {
    let mut cmd = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::WorktreeMutating,
        repo,
        false,
        ["worktree", "remove"],
    )?;
    if force {
        cmd.arg("--force");
    }
    cmd.arg(target_path);
    run_unit_cmd(cmd, "worktree-remove")
}

/// Prunes stale linked worktree metadata records.
pub fn prune_worktrees(repo: &GitCliRepo) -> Result<(), GitError> {
    let cmd = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::WorktreeMutating,
        repo,
        false,
        ["worktree", "prune"],
    )?;
    run_unit_cmd(cmd, "worktree-prune")
}

fn run_unit_cmd(mut cmd: Command, label: &'static str) -> Result<(), GitError> {
    let output = cmd.output().map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: label,
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    Ok(())
}
