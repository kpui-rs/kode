// @author kongweiguang

//! Branch listing (with ahead/behind and worktree occupation), creation, and safe checkout.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::git::command::{args, checked, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId};

use super::commit::{RepoOpState, detect_repo_op_state, read_symbolic_head};

/// One local or remote Git branch with live ahead/behind and worktree metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchEntry {
    name: String,
    full_ref: String,
    is_remote: bool,
    remote_name: Option<String>,
    is_current: bool,
    oid: Option<GitObjectId>,
    upstream: Option<String>,
    ahead: u64,
    behind: u64,
    worktree_path: Option<PathBuf>,
    occupied_by_other_worktree: bool,
}

impl BranchEntry {
    /// Returns the short display name (for example `main` or `origin/main`).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the full Git ref name (for example `refs/heads/main`).
    #[must_use]
    pub fn full_ref(&self) -> &str {
        &self.full_ref
    }

    /// Returns `true` for remote-tracking branches under `refs/remotes/`.
    #[must_use]
    pub const fn is_remote(&self) -> bool {
        self.is_remote
    }

    /// Returns the remote name when this is a remote-tracking branch.
    #[must_use]
    pub fn remote_name(&self) -> Option<&str> {
        self.remote_name.as_deref()
    }

    /// Returns `true` when this branch is currently checked out in this worktree.
    #[must_use]
    pub const fn is_current(&self) -> bool {
        self.is_current
    }

    /// Returns the target commit OID of this branch.
    #[must_use]
    pub fn oid(&self) -> Option<&GitObjectId> {
        self.oid.as_ref()
    }

    /// Returns the configured upstream short name, if any.
    #[must_use]
    pub fn upstream(&self) -> Option<&str> {
        self.upstream.as_deref()
    }

    /// Returns ahead commit count relative to upstream.
    #[must_use]
    pub const fn ahead(&self) -> u64 {
        self.ahead
    }

    /// Returns behind commit count relative to upstream.
    #[must_use]
    pub const fn behind(&self) -> u64 {
        self.behind
    }

    /// Returns the worktree path where this branch is checked out, if any.
    #[must_use]
    pub fn worktree_path(&self) -> Option<&Path> {
        self.worktree_path.as_deref()
    }

    /// Returns `true` when another linked worktree currently holds this branch.
    #[must_use]
    pub const fn occupied_by_other_worktree(&self) -> bool {
        self.occupied_by_other_worktree
    }
}

/// Complete local and remote branch inventory for the Branch popup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchList {
    current_branch: Option<String>,
    detached_head_oid: Option<GitObjectId>,
    local: Vec<BranchEntry>,
    remote: Vec<BranchEntry>,
}

impl BranchList {
    /// Returns the active local branch name, or `None` when `HEAD` is detached or unborn.
    #[must_use]
    pub fn current_branch(&self) -> Option<&str> {
        self.current_branch.as_deref()
    }

    /// Returns the commit OID of detached `HEAD`, if currently detached.
    #[must_use]
    pub fn detached_head_oid(&self) -> Option<&GitObjectId> {
        self.detached_head_oid.as_ref()
    }

    /// Returns local branches under `refs/heads/`.
    #[must_use]
    pub fn local(&self) -> &[BranchEntry] {
        &self.local
    }

    /// Returns remote-tracking branches under `refs/remotes/` (excluding `*/HEAD`).
    #[must_use]
    pub fn remote(&self) -> &[BranchEntry] {
        &self.remote
    }
}

/// Lists local and remote branches with ahead/behind counts, detached state, and worktree locks.
pub fn list_branches(repo: &GitCliRepo) -> Result<BranchList, GitError> {
    let symbolic = read_symbolic_head(repo)?;
    let current_branch = symbolic
        .as_deref()
        .and_then(|value| value.strip_prefix("refs/heads/"))
        .map(str::to_owned);
    let detached_head_oid = if symbolic.is_none() {
        repo.head_oid()?
    } else {
        None
    };

    let occupied = list_worktree_branches(repo)?;
    let current_wt = canonical_or_self(repo.worktree_dir());
    let output = checked(
        repo.worktree_dir(),
        &args(&[
            "for-each-ref",
            "--format=%(refname)%00%(refname:short)%00%(objectname)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(HEAD)",
            "refs/heads",
            "refs/remotes",
        ]),
        None,
        None,
        "git for-each-ref",
    )?;
    let text = String::from_utf8_lossy(&output);
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for line in text.lines() {
        if let Some(entry) = parse_branch_line(line, repo, &occupied, &current_wt) {
            if entry.is_remote {
                remote.push(entry);
            } else {
                local.push(entry);
            }
        }
    }
    local.sort_by(|left, right| {
        right
            .is_current
            .cmp(&left.is_current)
            .then_with(|| left.name.cmp(&right.name))
    });
    remote.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(BranchList {
        current_branch,
        detached_head_oid,
        local,
        remote,
    })
}

/// Parses one NUL-delimited `git for-each-ref` record into a typed `BranchEntry`.
fn parse_branch_line(
    line: &str,
    repo: &GitCliRepo,
    occupied: &BTreeMap<String, PathBuf>,
    current_wt: &Path,
) -> Option<BranchEntry> {
    if line.is_empty() {
        return None;
    }
    let parts: Vec<&str> = line.split('\0').collect();
    if parts.len() < 6 {
        return None;
    }
    let full_ref = parts[0];
    let short_name = parts[1];
    if full_ref.ends_with("/HEAD") {
        return None;
    }
    let is_remote = full_ref.starts_with("refs/remotes/");
    let remote_name = is_remote
        .then(|| short_name.split_once('/').map(|(r, _)| r.to_owned()))
        .flatten();
    let oid = if parts[2].is_empty() {
        None
    } else {
        GitObjectId::parse(parts[2].to_owned(), repo.object_format()).ok()
    };
    let upstream = (!parts[3].is_empty()).then(|| parts[3].to_owned());
    let (ahead, behind) = parse_track_counts(parts[4]);
    let is_current = parts[5].trim() == "*";
    let worktree_path = occupied.get(full_ref).cloned();
    let occupied_by_other_worktree = worktree_path
        .as_deref()
        .is_some_and(|path| canonical_or_self(path) != current_wt);
    Some(BranchEntry {
        name: short_name.to_owned(),
        full_ref: full_ref.to_owned(),
        is_remote,
        remote_name,
        is_current,
        oid,
        upstream,
        ahead,
        behind,
        worktree_path,
        occupied_by_other_worktree,
    })
}

/// Creates a new local branch at `start_point` (default `HEAD`) and optionally checks it out.
pub fn create_branch(
    repo: &GitCliRepo,
    name: &str,
    start_point: Option<&str>,
    checkout: bool,
) -> Result<GitObjectId, GitError> {
    let name = name.trim();
    if name.is_empty() || name.starts_with('-') {
        return Err(GitError::CommandFailed {
            command: "git branch",
            status: None,
            stderr: "branch name cannot be empty or start with '-'".to_owned(),
        });
    }
    let check = run(
        repo.worktree_dir(),
        &args(&["check-ref-format", "--branch", name]),
        None,
        None,
        "git check-ref-format",
    )?;
    if !check.status.success() {
        return Err(GitError::CommandFailed {
            command: "git check-ref-format",
            status: check.status.code(),
            stderr: String::from_utf8_lossy(&check.stderr).trim().to_owned(),
        });
    }
    if checkout {
        ensure_checkout_allowed(repo)?;
        let mut command = args(&["checkout", "-b", name]);
        if let Some(start) = start_point.map(str::trim).filter(|value| !value.is_empty()) {
            command.push(start.into());
        }
        checked(repo.worktree_dir(), &command, None, None, "git checkout -b")?;
    } else {
        let mut command = args(&["branch", name]);
        if let Some(start) = start_point.map(str::trim).filter(|value| !value.is_empty()) {
            command.push(start.into());
        }
        checked(repo.worktree_dir(), &command, None, None, "git branch")?;
    }
    resolve_ref_oid(repo, &format!("refs/heads/{name}"))
}

/// Checks out a local or remote-tracking branch using `git switch` (never `git checkout`).
pub fn checkout_branch(repo: &GitCliRepo, target: &str) -> Result<GitObjectId, GitError> {
    let target = target.trim();
    if target.is_empty() || target.starts_with('-') {
        return Err(checkout_error("invalid branch target"));
    }
    ensure_checkout_allowed(repo)?;

    let (resolved_ref, is_remote) = resolve_checkout_target(repo, target)?;
    let occupied = list_worktree_branches(repo)?;
    let current_wt = canonical_or_self(repo.worktree_dir());

    let expected_local_ref = if is_remote {
        let (remote, local_name) = resolved_ref
            .strip_prefix("refs/remotes/")
            .and_then(|rest| rest.split_once('/'))
            .ok_or_else(|| checkout_error(format!("invalid remote branch ref '{resolved_ref}'")))?;
        if remote.is_empty()
            || local_name.is_empty()
            || local_name == "HEAD"
            || local_name.starts_with('-')
        {
            return Err(checkout_error(format!(
                "invalid remote branch ref '{resolved_ref}'"
            )));
        }
        let local_ref = format!("refs/heads/{local_name}");
        ensure_not_occupied(&occupied, &current_wt, &local_ref, local_name)?;
        checked(
            repo.worktree_dir(),
            &args(&["switch", "-c", local_name, "--track", &resolved_ref]),
            None,
            None,
            "git switch --track",
        )?;
        local_ref
    } else {
        let short = resolved_ref
            .strip_prefix("refs/heads/")
            .filter(|s| !s.is_empty() && !s.starts_with('-'))
            .ok_or_else(|| checkout_error(format!("invalid local branch ref '{resolved_ref}'")))?;
        ensure_not_occupied(&occupied, &current_wt, &resolved_ref, short)?;
        checked(
            repo.worktree_dir(),
            &args(&["switch", "--no-guess", short]),
            None,
            None,
            "git switch --no-guess",
        )?;
        resolved_ref
    };

    let symbolic_head = read_symbolic_head(repo)?;
    if symbolic_head.as_deref() != Some(expected_local_ref.as_str()) {
        return Err(checkout_error(format!(
            "HEAD resolved to '{}' instead of expected '{expected_local_ref}'",
            symbolic_head.as_deref().unwrap_or("detached")
        )));
    }
    repo.head_oid()?.ok_or(GitError::InvalidGitOutput {
        command: "rev-parse HEAD",
    })
}

/// Resolves a full or short branch target to a verified existing `(full_ref, is_remote)` pair.
fn resolve_checkout_target(repo: &GitCliRepo, target: &str) -> Result<(String, bool), GitError> {
    if let Some((is_remote, kind)) = target
        .starts_with("refs/heads/")
        .then_some((false, "local"))
        .or_else(|| {
            target
                .starts_with("refs/remotes/")
                .then_some((true, "remote"))
        })
    {
        if !ref_exists(repo, target)? {
            return Err(checkout_error(format!(
                "{kind} branch ref '{target}' no longer exists; refresh branches before switching"
            )));
        }
        return Ok((target.to_owned(), is_remote));
    }
    if target.starts_with("refs/") {
        return Err(checkout_error(format!(
            "unsupported ref namespace: '{target}'"
        )));
    }

    let local_ref = format!("refs/heads/{target}");
    let remote_ref = format!("refs/remotes/{target}");
    match (
        ref_exists(repo, &local_ref)?,
        ref_exists(repo, &remote_ref)?,
    ) {
        (true, true) => Err(checkout_error(format!(
            "branch target '{target}' is ambiguous between local and remote refs"
        ))),
        (true, false) => Ok((local_ref, false)),
        (false, true) => Ok((remote_ref, true)),
        (false, false) => Err(checkout_error(format!(
            "branch '{target}' no longer exists; refresh branches before switching"
        ))),
    }
}

/// Rejects switching to a local branch currently held by another linked worktree.
fn ensure_not_occupied(
    occupied: &BTreeMap<String, PathBuf>,
    current_wt: &Path,
    local_ref: &str,
    short: &str,
) -> Result<(), GitError> {
    if let Some(other_wt) = occupied.get(local_ref)
        && canonical_or_self(other_wt) != current_wt
    {
        return Err(checkout_error(format!(
            "branch '{short}' is already checked out in worktree {}",
            other_wt.display()
        )));
    }
    Ok(())
}

/// Constructs a structured checkout failure error.
fn checkout_error(detail: impl Into<String>) -> GitError {
    GitError::CommandFailed {
        command: "git switch",
        status: None,
        stderr: detail.into(),
    }
}

/// Refuses branch switches while a merge, rebase, cherry-pick, revert, or bisect is active.
fn ensure_checkout_allowed(repo: &GitCliRepo) -> Result<(), GitError> {
    let op = detect_repo_op_state(repo);
    if op != RepoOpState::Normal {
        return Err(GitError::CommandFailed {
            command: "git checkout",
            status: None,
            stderr: format!("cannot switch branch while {} is in progress", op.label()),
        });
    }
    Ok(())
}

/// Maps `refs/heads/<name>` to the worktree directory currently checking it out.
fn list_worktree_branches(repo: &GitCliRepo) -> Result<BTreeMap<String, PathBuf>, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["worktree", "list", "--porcelain"]),
        None,
        None,
        "git worktree list",
    )?;
    let text = String::from_utf8_lossy(&output);
    let mut map = BTreeMap::new();
    let mut current_path: Option<PathBuf> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            current_path = Some(PathBuf::from(path));
        } else if let Some(branch_ref) = line.strip_prefix("branch ") {
            if let Some(path) = &current_path {
                map.insert(branch_ref.to_owned(), path.clone());
            }
        } else if line.is_empty() {
            current_path = None;
        }
    }
    Ok(map)
}

/// Parses `ahead N, behind M` from `%(upstream:track,nobracket)`.
fn parse_track_counts(track: &str) -> (u64, u64) {
    let mut ahead = 0_u64;
    let mut behind = 0_u64;
    for part in track.split(',') {
        let trimmed = part.trim();
        if let Some(value) = trimmed.strip_prefix("ahead ") {
            ahead = value.trim().parse().unwrap_or(0);
        } else if let Some(value) = trimmed.strip_prefix("behind ") {
            behind = value.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

/// Reports whether a full Git ref exists.
fn ref_exists(repo: &GitCliRepo, full_ref: &str) -> Result<bool, GitError> {
    let output = run(
        repo.worktree_dir(),
        &args(&["show-ref", "--verify", "--quiet", full_ref]),
        None,
        None,
        "git show-ref",
    )?;
    Ok(output.status.success())
}

/// Resolves a ref to a commit OID.
fn resolve_ref_oid(repo: &GitCliRepo, full_ref: &str) -> Result<GitObjectId, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["rev-parse", "--verify", full_ref]),
        None,
        None,
        "git rev-parse",
    )?;
    GitObjectId::parse(single_line(&output, "git rev-parse")?, repo.object_format())
}

/// Canonicalizes a path when possible for reliable worktree equality comparisons.
fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
