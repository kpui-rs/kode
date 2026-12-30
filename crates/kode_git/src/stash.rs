// @author kongweiguang
#![deny(unsafe_code)]

//! Stash Manager lifecycle with dirty-worktree preflight and conflict-safe `Pop` semantics.

use std::collections::BTreeSet;

use crate::{GitCliRepo, GitError, redact_sensitive_text};

/// One parsed entry from `git stash list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashEntry {
    pub index: usize,
    pub selector: String,
    pub branch: String,
    pub message: String,
    pub relative_time: String,
    pub file_count: usize,
}

/// Options controlling `git stash push`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StashSaveOptions {
    pub message: String,
    pub include_untracked: bool,
    pub keep_index: bool,
}

/// Outcome of applying or popping a stash while preserving conflicted entries safely.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StashPopOutcome {
    /// Cleanly applied (and dropped if called via [`pop_stash`]).
    Applied,
    /// Blocked before mutation because local uncommitted edits overlap stash paths.
    DirtyPreflightBlocked { overlapping_paths: Vec<String> },
    /// Conflicts occurred during apply; the stash entry was intentionally preserved.
    ConflictPreservedStash {
        stash_selector: String,
        conflict_paths: Vec<String>,
    },
}

/// Lists all stashes with branch tag, message, relative time, and touched file counts.
pub fn list_stashes(repo: &GitCliRepo) -> Result<Vec<StashEntry>, GitError> {
    let out = git_cmd(
        repo,
        &["stash", "list", "--format=%gd\t%cr\t%gs"],
        "stash-list",
    )?;
    let mut entries = Vec::new();
    for (idx, line) in out.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let selector = parts.next().unwrap_or("").to_owned();
        let relative_time = parts.next().unwrap_or("").to_owned();
        let subject = parts.next().unwrap_or("");
        let (branch, message) = parse_stash_subject(subject);
        let file_count = stash_paths(repo, &selector).map_or(0, |p| p.len());
        entries.push(StashEntry {
            index: idx,
            selector,
            branch,
            message,
            relative_time,
            file_count,
        });
    }
    Ok(entries)
}

/// Saves working-tree changes into a new stash entry.
pub fn save_stash(repo: &GitCliRepo, opts: &StashSaveOptions) -> Result<String, GitError> {
    let mut args = vec!["stash", "push"];
    if opts.include_untracked {
        args.push("-u");
    }
    if opts.keep_index {
        args.push("--keep-index");
    }
    if !opts.message.trim().is_empty() {
        args.push("-m");
        args.push(opts.message.trim());
    }
    git_cmd(repo, &args, "stash-push")
}

/// Returns the unified diff text for one stash selector (e.g. `stash@{0}`).
pub fn stash_diff(repo: &GitCliRepo, selector: &str) -> Result<String, GitError> {
    git_cmd(
        repo,
        &["stash", "show", "-p", "--include-untracked", selector],
        "stash-diff",
    )
}

/// Returns normalized paths modified by one stash entry.
pub fn stash_paths(repo: &GitCliRepo, selector: &str) -> Result<Vec<String>, GitError> {
    let out = git_cmd(
        repo,
        &[
            "stash",
            "show",
            "--name-only",
            "--include-untracked",
            selector,
        ],
        "stash-paths",
    )?;
    Ok(out
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Checks whether uncommitted local changes overlap with files modified by `selector`.
pub fn preflight_stash_apply(repo: &GitCliRepo, selector: &str) -> Result<Vec<String>, GitError> {
    let target_paths: BTreeSet<String> = stash_paths(repo, selector)?.into_iter().collect();
    if target_paths.is_empty() {
        return Ok(Vec::new());
    }
    let dirty_paths = current_dirty_paths(repo)?;
    Ok(dirty_paths
        .into_iter()
        .filter(|path| target_paths.contains(path))
        .collect())
}

/// Applies `selector` without dropping it; runs dirty preflight unless `force` is `true`.
pub fn apply_stash(
    repo: &GitCliRepo,
    selector: &str,
    force: bool,
) -> Result<StashPopOutcome, GitError> {
    if !force {
        let overlaps = preflight_stash_apply(repo, selector)?;
        if !overlaps.is_empty() {
            return Ok(StashPopOutcome::DirtyPreflightBlocked {
                overlapping_paths: overlaps,
            });
        }
    }
    apply_stash_inner(repo, selector)
}

/// Pops `selector` safely: on any conflict, NEVER drops the stash entry so work is never lost.
///
/// Rationale: `git stash pop` drops only on clean apply, and running `apply` then checking
/// unmerged paths explicitly guarantees conflicted entries stay available for 3-Pane Merge.
pub fn pop_stash(
    repo: &GitCliRepo,
    selector: &str,
    force: bool,
) -> Result<StashPopOutcome, GitError> {
    let outcome = apply_stash(repo, selector, force)?;
    if outcome == StashPopOutcome::Applied {
        drop_stash(repo, selector)?;
    }
    Ok(outcome)
}

/// Creates and checks out a new branch rooted at `selector`.
pub fn branch_from_stash(
    repo: &GitCliRepo,
    branch_name: &str,
    selector: &str,
) -> Result<(), GitError> {
    let _ = git_cmd(
        repo,
        &["stash", "branch", branch_name, selector],
        "stash-branch",
    )?;
    Ok(())
}

/// Explicitly drops one stash entry (`git stash drop <selector>`).
pub fn drop_stash(repo: &GitCliRepo, selector: &str) -> Result<(), GitError> {
    let _ = git_cmd(repo, &["stash", "drop", selector], "stash-drop")?;
    Ok(())
}

/// Pushes working-tree changes with an optional message and untracked-file flag.
pub fn stash_push(
    repo: &GitCliRepo,
    message: &str,
    include_untracked: bool,
) -> Result<String, GitError> {
    save_stash(
        repo,
        &StashSaveOptions {
            message: message.to_owned(),
            include_untracked,
            keep_index: false,
        },
    )
}

/// Applies `stash@{index}` without dropping it, running dirty-worktree preflight first.
pub fn stash_apply(repo: &GitCliRepo, index: usize) -> Result<StashPopOutcome, GitError> {
    let selector = format!("stash@{{{index}}}");
    apply_stash(repo, &selector, false)
}

/// Pops `stash@{index}` safely: runs dirty preflight and never drops on conflict.
pub fn stash_pop(repo: &GitCliRepo, index: usize) -> Result<StashPopOutcome, GitError> {
    let selector = format!("stash@{{{index}}}");
    pop_stash(repo, &selector, false)
}

/// Drops `stash@{index}` explicitly, returning a typed `GitError` if the entry is missing.
pub fn stash_drop(repo: &GitCliRepo, index: usize) -> Result<(), GitError> {
    let selector = format!("stash@{{{index}}}");
    drop_stash(repo, &selector)
}

fn apply_stash_inner(repo: &GitCliRepo, selector: &str) -> Result<StashPopOutcome, GitError> {
    let output = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::WorktreeMutating,
        repo,
        false,
        ["stash", "apply", selector],
    )?
    .env("GIT_TERMINAL_PROMPT", "0")
    .output()
    .map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if output.status.success() {
        return Ok(StashPopOutcome::Applied);
    }
    let conflicts = current_conflict_paths(repo)?;
    if !conflicts.is_empty() {
        return Ok(StashPopOutcome::ConflictPreservedStash {
            stash_selector: selector.to_owned(),
            conflict_paths: conflicts,
        });
    }
    let stderr = redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
    Err(GitError::CommandFailed {
        command: "stash-apply",
        status: output.status.code(),
        stderr,
    })
}

fn current_dirty_paths(repo: &GitCliRepo) -> Result<Vec<String>, GitError> {
    let output = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::ReadOnly,
        repo,
        false,
        [
            "-c",
            "core.quotepath=false",
            "status",
            "--porcelain=v1",
            "-z",
        ],
    )?
    .output()
    .map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "status-dirty",
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let mut paths = Vec::new();
    let mut iter = raw.split('\0');
    while let Some(entry) = iter.next() {
        if entry.len() < 4 {
            continue;
        }
        let code = &entry[..2];
        let path = &entry[3..];
        paths.push(path.replace('\\', "/"));
        if code.starts_with('R') || code.starts_with('C') {
            let _ = iter.next();
        }
    }
    Ok(paths)
}

fn current_conflict_paths(repo: &GitCliRepo) -> Result<Vec<String>, GitError> {
    let output = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::ReadOnly,
        repo,
        false,
        ["diff", "--name-only", "--diff-filter=U"],
    )?
    .output()
    .map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

fn parse_stash_subject(subject: &str) -> (String, String) {
    if let Some((prefix, msg)) = subject.split_once(": ") {
        let branch = prefix
            .strip_prefix("WIP on ")
            .or_else(|| prefix.strip_prefix("On "))
            .unwrap_or(prefix);
        (branch.to_owned(), msg.to_owned())
    } else {
        (String::new(), subject.to_owned())
    }
}

fn git_cmd(repo: &GitCliRepo, args: &[&str], label: &'static str) -> Result<String, GitError> {
    let arguments = args
        .iter()
        .copied()
        .map(std::ffi::OsString::from)
        .collect::<Vec<_>>();
    let op_kind = crate::git::isolation::classify_git_operation(&arguments);
    let mut cmd = crate::git::isolation::GitCommandIsolation::build_command(
        op_kind, repo, false, &arguments,
    )?;
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    if args.first().copied() == Some("stash") && args.get(1).copied() == Some("push") {
        // Git's internal `stash push -u` cleanup relies on non-literal pathspecs, so
        // keeping GIT_LITERAL_PATHSPECS=1 silently leaves untracked files behind.
        cmd.env_remove("GIT_LITERAL_PATHSPECS");
    }
    let output = cmd
        .output()
    .map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: label,
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
