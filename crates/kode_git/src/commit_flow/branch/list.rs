// @author kongweiguang

//! Branch inventory parsing, worktree occupation map, and shared ref helpers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::git::command::{args, checked, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId};

use super::super::commit::read_symbolic_head;
use super::types::{BranchEntry, BranchList};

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

/// Maps `refs/heads/<name>` to the worktree directory currently checking it out.
pub(super) fn list_worktree_branches(
    repo: &GitCliRepo,
) -> Result<BTreeMap<String, PathBuf>, GitError> {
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

/// Reports whether a full Git ref exists.
pub(super) fn ref_exists(repo: &GitCliRepo, full_ref: &str) -> Result<bool, GitError> {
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
pub(super) fn resolve_ref_oid(repo: &GitCliRepo, full_ref: &str) -> Result<GitObjectId, GitError> {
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
pub(super) fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Reads the configured upstream short name for one local branch, if present.
pub(super) fn read_upstream_short(
    repo: &GitCliRepo,
    local_name: &str,
) -> Result<Option<String>, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&[
            "for-each-ref",
            "--format=%(upstream:short)",
            &format!("refs/heads/{local_name}"),
        ]),
        None,
        None,
        "git for-each-ref",
    )?;
    let raw = String::from_utf8_lossy(&output).trim().to_owned();
    let upstream = raw.lines().next().unwrap_or("").trim();
    Ok((!upstream.is_empty()).then(|| upstream.to_owned()))
}
