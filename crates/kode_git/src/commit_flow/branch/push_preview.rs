// @author kongweiguang

//! Outgoing push preview with remote/branch mapping, pending commits, and diverged detection.

use crate::RepoId;
use crate::git::command::{args, checked, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId};
use crate::push_preview::{OutgoingCommitItem, OutgoingRepoPreview};
use crate::redact::redact_text;

use super::super::commit::read_symbolic_head;
use super::list::ref_exists;

const MAX_PREVIEW_COMMITS: usize = 200;

/// Validated push preview plus the exact OID/upstream plan confirmed by the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushPreviewPlan {
    preview: OutgoingRepoPreview,
    expected_oid: GitObjectId,
    local_branch: String,
    remote_branch: String,
    remote: String,
    set_upstream: bool,
    ahead: u64,
    behind: u64,
}

impl PushPreviewPlan {
    /// Returns the UI-facing outgoing preview model.
    #[must_use]
    pub const fn preview(&self) -> &OutgoingRepoPreview {
        &self.preview
    }

    /// Returns the commit OID bound to this push confirmation.
    #[must_use]
    pub const fn expected_oid(&self) -> &GitObjectId {
        &self.expected_oid
    }

    /// Returns the local branch that owns `HEAD`.
    #[must_use]
    pub fn local_branch(&self) -> &str {
        &self.local_branch
    }

    /// Returns the target remote branch name (without `refs/heads/`).
    #[must_use]
    pub fn remote_branch(&self) -> &str {
        &self.remote_branch
    }

    /// Returns the target remote name.
    #[must_use]
    pub fn remote(&self) -> &str {
        &self.remote
    }

    /// Returns `true` when the first push must set upstream (`-u` semantics).
    #[must_use]
    pub const fn set_upstream(&self) -> bool {
        self.set_upstream
    }

    /// Returns commits only on the local side relative to the remote-tracking ref.
    #[must_use]
    pub const fn ahead(&self) -> u64 {
        self.ahead
    }

    /// Returns commits only on the remote-tracking ref relative to local `HEAD`.
    #[must_use]
    pub const fn behind(&self) -> u64 {
        self.behind
    }
}

/// Builds the push preview for the current branch without contacting the network.
pub fn build_push_preview(repo: &GitCliRepo) -> Result<PushPreviewPlan, GitError> {
    let symbolic = read_symbolic_head(repo)?;
    let local_branch = symbolic
        .as_deref()
        .and_then(|value| value.strip_prefix("refs/heads/"))
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| push_error("HEAD is detached; checkout a branch before pushing"))?;
    let expected_oid = repo
        .head_oid()?
        .ok_or_else(|| push_error("cannot push an unborn branch with no commits"))?;
    let (remote, remote_branch, set_upstream) = resolve_push_target(repo, &local_branch)?;
    let remote_ref = if remote == "." {
        format!("refs/heads/{remote_branch}")
    } else {
        format!("refs/remotes/{remote}/{remote_branch}")
    };
    let remote_ref_exists = ref_exists(repo, &remote_ref)?;
    let (ahead, behind, diverged) = if remote_ref_exists {
        let (ahead, behind) = ahead_behind(repo, &remote_ref, &expected_oid)?;
        (ahead, behind, ahead > 0 && behind > 0)
    } else {
        let ahead = rev_list_count_not_remote(repo, &expected_oid)?;
        (ahead, 0, false)
    };
    let commits = if ahead > 0 {
        load_outgoing_commits(repo, &remote_ref, remote_ref_exists)?
    } else {
        Vec::new()
    };
    let label = repo
        .worktree_dir()
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("repository")
        .to_owned();
    let preview = OutgoingRepoPreview {
        repo_id: RepoId::new(1),
        label,
        remote: remote.clone(),
        local_branch: local_branch.clone(),
        remote_branch: remote_branch.clone(),
        needs_set_upstream: set_upstream,
        diverged,
        force_with_lease: false,
        skip: false,
        commits,
    };
    Ok(PushPreviewPlan {
        preview,
        expected_oid,
        local_branch,
        remote_branch,
        remote,
        set_upstream,
        ahead,
        behind,
    })
}

/// Resolves `(remote, remote_branch, needs_set_upstream)` from upstream config or first remote.
fn resolve_push_target(
    repo: &GitCliRepo,
    local_branch: &str,
) -> Result<(String, String, bool), GitError> {
    let upstream = run(
        repo.worktree_dir(),
        &args(&["rev-parse", "--symbolic-full-name", "@{upstream}"]),
        None,
        None,
        "git rev-parse @{upstream}",
    )?;
    if upstream.status.success()
        && let Ok(full) = single_line(&upstream.stdout, "git rev-parse @{upstream}")
    {
        if let Some(rest) = full.strip_prefix("refs/remotes/")
            && let Some((remote, branch)) = rest.split_once('/')
            && !remote.is_empty()
            && !branch.is_empty()
        {
            return Ok((remote.to_owned(), branch.to_owned(), false));
        }
        if let Some(branch) = full.strip_prefix("refs/heads/")
            && !branch.is_empty()
        {
            return Ok((".".to_owned(), branch.to_owned(), false));
        }
    }
    let remotes_output = checked(
        repo.worktree_dir(),
        &args(&["remote"]),
        None,
        None,
        "git remote",
    )?;
    let remotes: Vec<String> = String::from_utf8_lossy(&remotes_output)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    let remote = if remotes.iter().any(|name| name == "origin") {
        "origin".to_owned()
    } else {
        remotes
            .into_iter()
            .next()
            .ok_or_else(|| push_error("no Git remote is configured"))?
    };
    Ok((remote, local_branch.to_owned(), true))
}

/// Computes `(ahead, behind)` between a remote-tracking ref and local `HEAD`.
fn ahead_behind(
    repo: &GitCliRepo,
    remote_ref: &str,
    head: &GitObjectId,
) -> Result<(u64, u64), GitError> {
    let range = format!("{remote_ref}...{}", head.as_str());
    let output = checked(
        repo.worktree_dir(),
        &args(&["rev-list", "--left-right", "--count", &range]),
        None,
        None,
        "git rev-list --left-right",
    )?;
    let text = String::from_utf8_lossy(&output);
    let mut parts = text.split_whitespace();
    let behind = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let ahead = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    Ok((ahead, behind))
}

/// Counts commits reachable from `HEAD` that are not present on any remote-tracking ref.
fn rev_list_count_not_remote(repo: &GitCliRepo, head: &GitObjectId) -> Result<u64, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["rev-list", "--count", head.as_str(), "--not", "--remotes"]),
        None,
        None,
        "git rev-list --count",
    )?;
    let text = single_line(&output, "git rev-list --count")?;
    text.parse::<u64>().map_err(|_| GitError::InvalidGitOutput {
        command: "git rev-list --count",
    })
}

/// Loads outgoing commit summaries, using the remote-tracking range when present.
fn load_outgoing_commits(
    repo: &GitCliRepo,
    remote_ref: &str,
    has_remote_tracking: bool,
) -> Result<Vec<OutgoingCommitItem>, GitError> {
    let mut argv: Vec<String> = vec![
        "log".to_owned(),
        format!("--max-count={MAX_PREVIEW_COMMITS}"),
        "--format=%H%x00%h%x00%s%x00%an%x00%ar%x1e".to_owned(),
    ];
    if has_remote_tracking {
        argv.push(format!("{remote_ref}..HEAD"));
    } else {
        argv.push("HEAD".to_owned());
        argv.push("--not".to_owned());
        argv.push("--remotes".to_owned());
    }
    let owned: Vec<&str> = argv.iter().map(String::as_str).collect();
    let output = checked(repo.worktree_dir(), &args(&owned), None, None, "git log")?;
    let text = String::from_utf8_lossy(&output);
    let mut commits = Vec::new();
    for record in text.split('\u{1e}') {
        let trimmed = record.trim_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        let fields: Vec<&str> = trimmed.split('\0').collect();
        if fields.len() < 5 {
            continue;
        }
        commits.push(OutgoingCommitItem {
            oid: fields[0].to_owned(),
            short_oid: fields[1].to_owned(),
            subject: fields[2].to_owned(),
            author: fields[3].to_owned(),
            time_label: fields[4].to_owned(),
        });
    }
    Ok(commits)
}

/// Constructs a structured push error with redacted detail.
fn push_error(detail: impl Into<String>) -> GitError {
    GitError::CommandFailed {
        command: "git push",
        status: None,
        stderr: redact_text(&detail.into()),
    }
}

/// Parses a hexadecimal OID with the repository's object format width.
pub(super) fn parse_oid_hex(repo: &GitCliRepo, hex: &str) -> Result<GitObjectId, GitError> {
    GitObjectId::parse(hex.trim().to_ascii_lowercase(), repo.object_format())
}
