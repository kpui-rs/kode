// @author kongweiguang
#![deny(unsafe_code)]

//! Porcelain-v2 unmerged conflict detection and active multi-step Git operation controls.

use crate::git::isolation::{GitCommandIsolation, GitOpKind};
use crate::git::{GitCliRepo, GitError};
use crate::redact_sensitive_text;

use super::FileContentStamp;
use super::super::commit::{RepoOpState, detect_repo_op_state};

/// Live multi-step Git operation state paired with real porcelain-v2 unmerged conflict paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveGitOp {
    pub kind: RepoOpState,
    pub unmerged_paths: Vec<String>,
    pub can_continue: bool,
    pub can_skip: bool,
    pub can_abort: bool,
}

impl Default for ActiveGitOp {
    fn default() -> Self {
        Self {
            kind: RepoOpState::Normal,
            unmerged_paths: Vec::new(),
            can_continue: false,
            can_skip: false,
            can_abort: false,
        }
    }
}

impl ActiveGitOp {
    /// Returns `true` when no merge, rebase, cherry-pick, revert, bisect, or mailbox op is active.
    #[must_use]
    pub const fn is_normal(&self) -> bool {
        self.kind.is_normal()
    }

    /// Constructs capability flags from a detected `RepoOpState` and parsed conflict paths.
    #[must_use]
    pub fn from_state(kind: RepoOpState, unmerged_paths: Vec<String>) -> Self {
        let can_continue = matches!(
            kind,
            RepoOpState::Merge
                | RepoOpState::Rebase
                | RepoOpState::CherryPick
                | RepoOpState::Revert
                | RepoOpState::ApplyMailbox
        );
        let can_skip = matches!(kind, RepoOpState::Rebase | RepoOpState::ApplyMailbox);
        let can_abort = !kind.is_normal();
        Self {
            kind,
            unmerged_paths,
            can_continue,
            can_skip,
            can_abort,
        }
    }
}

/// Parses unmerged (`u `) conflict paths from NUL-delimited `git status --porcelain=v2 -z` bytes.
///
/// Handles rename/copy (`2 `) records by skipping their paired NUL-delimited original path so it
/// can never be misclassified as an unmerged record.
#[must_use]
pub fn parse_porcelain_v2_unmerged(bytes: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut records = bytes.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let Some(&tag) = record.first() else {
            continue;
        };
        if tag == b'2' {
            // Skip the trailing NUL-delimited orig_path paired with rename/copy entries.
            let _orig = records.next();
            continue;
        }
        if tag != b'u' {
            continue;
        }
        let Ok(text) = std::str::from_utf8(record) else {
            continue;
        };
        // Format: u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>
        let mut parts = text.splitn(11, ' ');
        let mut path = None;
        for _ in 0..11 {
            path = parts.next();
        }
        if let Some(rel) = path.filter(|s| !s.is_empty()) {
            paths.push(rel.replace('\\', "/"));
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

/// Detects active merge/rebase/cherry-pick/revert/bisect/am state and live unmerged paths.
pub fn detect_active_git_op(repo: &GitCliRepo) -> Result<ActiveGitOp, GitError> {
    let kind = detect_repo_op_state(repo);
    let output = GitCommandIsolation::build_command(
        GitOpKind::ReadOnly,
        repo,
        false,
        ["status", "--porcelain=v2", "-z"],
    )?
    .env("GIT_OPTIONAL_LOCKS", "0")
    .env("GIT_TERMINAL_PROMPT", "0")
    .output()
    .map_err(|err| GitError::CommandFailed {
        command: "git status --porcelain=v2 -z",
        status: None,
        stderr: redact_sensitive_text(&err.to_string()),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "git status --porcelain=v2 -z",
            status: output.status.code(),
            stderr: redact_sensitive_text(&String::from_utf8_lossy(&output.stderr)),
        });
    }
    let unmerged_paths = parse_porcelain_v2_unmerged(&output.stdout);
    Ok(ActiveGitOp::from_state(kind, unmerged_paths))
}

/// Verifies optional on-disk content stamp before staging a resolved conflict via `git add`.
pub fn mark_conflict_resolved(
    repo: &GitCliRepo,
    rel_path: &str,
    expected_stamp: Option<FileContentStamp>,
) -> Result<(), GitError> {
    let normalized = rel_path.replace('\\', "/").trim().to_owned();
    if normalized.is_empty() || normalized.starts_with('/') || normalized.starts_with('-') {
        return Err(GitError::CommandFailed {
            command: "git add (mark resolved)",
            status: None,
            stderr: "invalid conflict file path".to_owned(),
        });
    }
    if let Some(stamp) = expected_stamp {
        let abs = repo.worktree_dir().join(&normalized);
        if let Err(stale) = stamp.verify_matches(&abs) {
            return Err(GitError::CommandFailed {
                command: "git add (mark resolved)",
                status: None,
                stderr: stale.to_string(),
            });
        }
    }
    let output = GitCommandIsolation::build_command(
        GitOpKind::WorktreeMutating,
        repo,
        false,
        ["add", "--", &normalized],
    )?
    .env("GIT_LITERAL_PATHSPECS", "1")
    .env("GIT_TERMINAL_PROMPT", "0")
    .output()
    .map_err(|err| GitError::CommandFailed {
        command: "git add (mark resolved)",
        status: None,
        stderr: redact_sensitive_text(&err.to_string()),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "git add (mark resolved)",
            status: output.status.code(),
            stderr: redact_sensitive_text(&String::from_utf8_lossy(&output.stderr)),
        });
    }
    Ok(())
}

/// Continues an active merge, rebase, cherry-pick, revert, or mailbox operation non-interactively.
pub fn continue_active_op(repo: &GitCliRepo) -> Result<String, GitError> {
    let active = detect_active_git_op(repo)?;
    if !active.unmerged_paths.is_empty() {
        return Err(GitError::CommandFailed {
            command: "git continue",
            status: None,
            stderr: format!(
                "resolve {} unmerged file(s) before continuing",
                active.unmerged_paths.len()
            ),
        });
    }
    let cmd_args: &[&str] = match active.kind {
        RepoOpState::Merge => &["merge", "--continue"],
        RepoOpState::Rebase => &["rebase", "--continue"],
        RepoOpState::CherryPick => &["cherry-pick", "--continue"],
        RepoOpState::Revert => &["revert", "--continue"],
        RepoOpState::ApplyMailbox => &["am", "--continue"],
        _ => {
            return Err(GitError::CommandFailed {
                command: "git continue",
                status: None,
                stderr: "no active operation to continue".to_owned(),
            });
        }
    };
    run_op_command(repo, cmd_args, "git continue")
}

/// Skips the current commit/patch during an active rebase or mailbox operation.
pub fn skip_active_op(repo: &GitCliRepo) -> Result<String, GitError> {
    let kind = detect_repo_op_state(repo);
    let cmd_args: &[&str] = match kind {
        RepoOpState::Rebase => &["rebase", "--skip"],
        RepoOpState::ApplyMailbox => &["am", "--skip"],
        _ => {
            return Err(GitError::CommandFailed {
                command: "git skip",
                status: None,
                stderr: "skip is only available during rebase or am".to_owned(),
            });
        }
    };
    run_op_command(repo, cmd_args, "git skip")
}

/// Aborts the active merge, rebase, cherry-pick, revert, bisect, or mailbox operation.
pub fn abort_active_op(repo: &GitCliRepo) -> Result<String, GitError> {
    let kind = detect_repo_op_state(repo);
    let cmd_args: &[&str] = match kind {
        RepoOpState::Merge => &["merge", "--abort"],
        RepoOpState::Rebase => &["rebase", "--abort"],
        RepoOpState::CherryPick => &["cherry-pick", "--abort"],
        RepoOpState::Revert => &["revert", "--abort"],
        RepoOpState::ApplyMailbox => &["am", "--abort"],
        RepoOpState::Bisect => &["bisect", "reset"],
        _ => {
            return Err(GitError::CommandFailed {
                command: "git abort",
                status: None,
                stderr: "no active operation to abort".to_owned(),
            });
        }
    };
    run_op_command(repo, cmd_args, "git abort")
}

fn run_op_command(repo: &GitCliRepo, args: &[&str], label: &'static str) -> Result<String, GitError> {
    let output = GitCommandIsolation::build_command(
        GitOpKind::WorktreeMutating,
        repo,
        false,
        args.iter().copied(),
    )?
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_EDITOR", "true")
    .output()
    .map_err(|err| GitError::CommandFailed {
        command: label,
        status: None,
        stderr: redact_sensitive_text(&err.to_string()),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: label,
            status: output.status.code(),
            stderr: redact_sensitive_text(&String::from_utf8_lossy(&output.stderr)),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
