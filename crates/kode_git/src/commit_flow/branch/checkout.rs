// @author kongweiguang

//! Safe branch creation and checkout (`git switch` only) with remote tracking plans.

use crate::git::command::{args, checked, run};
use crate::git::{GitCliRepo, GitError, GitObjectId};

use super::super::commit::{detect_repo_op_state, read_symbolic_head};
use super::list::{
    canonical_or_self, list_worktree_branches, read_upstream_short, ref_exists, resolve_ref_oid,
};
use super::name::validate_branch_name;

/// Resolved checkout plan separating display name, local ref, and remote tracking origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CheckoutPlan {
    pub(super) checkout_ref: String,
    pub(super) local_name: String,
    pub(super) local_full_ref: String,
    pub(super) is_remote_target: bool,
    pub(super) create_tracking_local: bool,
    pub(super) tracking_ref: Option<String>,
    pub(super) already_current: bool,
}

/// Result of preflight-checked branch creation; reports existing branches without mutating.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateBranchOutcome {
    name: String,
    full_ref: String,
    oid: Option<GitObjectId>,
    upstream: Option<String>,
    already_exists: bool,
}

impl CreateBranchOutcome {
    /// Returns the local branch short name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the full local ref (`refs/heads/<name>`).
    #[must_use]
    pub fn full_ref(&self) -> &str {
        &self.full_ref
    }

    /// Returns the commit OID the branch points at, or `None` for an unborn branch.
    #[must_use]
    pub fn oid(&self) -> Option<&GitObjectId> {
        self.oid.as_ref()
    }

    /// Returns the configured upstream short name after creation, if any.
    #[must_use]
    pub fn upstream(&self) -> Option<&str> {
        self.upstream.as_deref()
    }

    /// Returns `true` when the branch already existed and no mutation was performed.
    #[must_use]
    pub const fn already_exists(&self) -> bool {
        self.already_exists
    }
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

/// Creates a local branch with live validation, remote tracking, and existing-ref reporting.
///
/// When `start_point` is absent and exactly one remote-tracking branch has the same local
/// name (preferring `origin`), the new branch explicitly tracks that remote ref. If the branch
/// already exists this returns `already_exists = true` without touching the worktree.
#[allow(
    clippy::too_many_lines,
    reason = "One cohesive branch creation transaction keeps validation, tracking, and rollback together"
)]
pub fn create_branch_planned(
    repo: &GitCliRepo,
    name: &str,
    start_point: Option<&str>,
    checkout: bool,
) -> Result<CreateBranchOutcome, GitError> {
    let name = name.trim();
    validate_branch_name(name).map_err(branch_name_error)?;
    if checkout {
        ensure_checkout_allowed(repo)?;
    }
    let full_ref = format!("refs/heads/{name}");
    if ref_exists(repo, &full_ref)? {
        let oid = resolve_ref_oid(repo, &full_ref)?;
        return Ok(CreateBranchOutcome {
            name: name.to_owned(),
            full_ref,
            oid: Some(oid),
            upstream: read_upstream_short(repo, name)?,
            already_exists: true,
        });
    }
    let symbolic = read_symbolic_head(repo)?;
    if symbolic.as_deref() == Some(full_ref.as_str()) && repo.head_oid()?.is_none() {
        return Ok(CreateBranchOutcome {
            name: name.to_owned(),
            full_ref,
            oid: None,
            upstream: None,
            already_exists: true,
        });
    }
    let requested_start = start_point.map(str::trim).filter(|value| !value.is_empty());
    if requested_start.is_some_and(|value| value.starts_with('-')) {
        return Err(GitError::CommandFailed {
            command: "git branch",
            status: None,
            stderr: "start point cannot start with '-'".to_owned(),
        });
    }
    let tracking_ref = match requested_start {
        Some(start) => resolve_remote_start(repo, start)?,
        None => find_tracking_remote_for_name(repo, name)?,
    };
    let mut command: Vec<std::ffi::OsString> = if checkout {
        if tracking_ref.is_some() {
            args(&["switch", "-c", name, "--track"])
        } else {
            args(&["switch", "-c", name])
        }
    } else if tracking_ref.is_some() {
        args(&["branch", "--track", "--", name])
    } else {
        args(&["branch", "--", name])
    };
    let start_value = tracking_ref.as_deref().or(requested_start);
    if let Some(start) = start_value {
        if checkout {
            command.push("--end-of-options".into());
        }
        command.push(start.into());
    }
    let label = if checkout {
        "git switch -c"
    } else {
        "git branch"
    };
    let outcome = checked(repo.worktree_dir(), &command, None, None, label);
    if let Err(error) = outcome {
        if checkout && ref_exists(repo, &full_ref)? {
            let _ = run(
                repo.worktree_dir(),
                &args(&["update-ref", "-d", &full_ref]),
                None,
                None,
                "git update-ref",
            );
        }
        return Err(error);
    }
    let oid = if ref_exists(repo, &full_ref)? {
        Some(resolve_ref_oid(repo, &full_ref)?)
    } else {
        None
    };
    let upstream = read_upstream_short(repo, name)?;
    Ok(CreateBranchOutcome {
        name: name.to_owned(),
        full_ref,
        oid,
        upstream,
        already_exists: false,
    })
}

/// Checks out a local or remote-tracking branch using `git switch` (never `git checkout`).
pub fn checkout_branch(repo: &GitCliRepo, target: &str) -> Result<GitObjectId, GitError> {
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
    if plan.create_tracking_local {
        let remote_ref = plan
            .tracking_ref
            .as_deref()
            .ok_or_else(|| checkout_error("remote tracking ref is unavailable"))?;
        checked(
            repo.worktree_dir(),
            &args(&["switch", "-c", &plan.local_name, "--track", remote_ref]),
            None,
            None,
            "git switch --track",
        )?;
    } else {
        checked(
            repo.worktree_dir(),
            &args(&["switch", "--no-guess", &plan.local_name]),
            None,
            None,
            "git switch --no-guess",
        )?;
    }
    let symbolic_head = read_symbolic_head(repo)?;
    if symbolic_head.as_deref() != Some(plan.local_full_ref.as_str()) {
        return Err(checkout_error(format!(
            "HEAD resolved to '{}' instead of expected '{}'",
            symbolic_head.as_deref().unwrap_or("detached"),
            plan.local_full_ref
        )));
    }
    repo.head_oid()?.ok_or(GitError::InvalidGitOutput {
        command: "rev-parse HEAD",
    })
}

/// Resolves a full or short checkout target into explicit local/tracking semantics.
pub(super) fn resolve_checkout_plan(
    repo: &GitCliRepo,
    target: &str,
) -> Result<CheckoutPlan, GitError> {
    let target = target.trim();
    if target.is_empty() || target.starts_with('-') {
        return Err(checkout_error("invalid branch target"));
    }
    let (resolved_ref, is_remote) = resolve_checkout_target(repo, target)?;
    let symbolic = read_symbolic_head(repo)?;
    if is_remote {
        let rest = resolved_ref
            .strip_prefix("refs/remotes/")
            .ok_or_else(|| checkout_error(format!("invalid remote branch ref '{resolved_ref}'")))?;
        let (remote, local_name) = rest
            .split_once('/')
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
        let local_full_ref = format!("refs/heads/{local_name}");
        let local_exists = ref_exists(repo, &local_full_ref)?;
        let already_current = symbolic.as_deref() == Some(local_full_ref.as_str());
        Ok(CheckoutPlan {
            checkout_ref: if local_exists {
                local_full_ref.clone()
            } else {
                resolved_ref.clone()
            },
            local_name: local_name.to_owned(),
            local_full_ref,
            is_remote_target: true,
            create_tracking_local: !local_exists,
            tracking_ref: Some(resolved_ref),
            already_current,
        })
    } else {
        let short = resolved_ref
            .strip_prefix("refs/heads/")
            .filter(|s| !s.is_empty() && !s.starts_with('-'))
            .ok_or_else(|| checkout_error(format!("invalid local branch ref '{resolved_ref}'")))?;
        let already_current = symbolic.as_deref() == Some(resolved_ref.as_str());
        Ok(CheckoutPlan {
            checkout_ref: resolved_ref.clone(),
            local_name: short.to_owned(),
            local_full_ref: resolved_ref,
            is_remote_target: false,
            create_tracking_local: false,
            tracking_ref: None,
            already_current,
        })
    }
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
pub(super) fn ensure_not_occupied(
    occupied: &std::collections::BTreeMap<String, std::path::PathBuf>,
    current_wt: &std::path::Path,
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
pub(super) fn checkout_error(detail: impl Into<String>) -> GitError {
    GitError::CommandFailed {
        command: "git switch",
        status: None,
        stderr: detail.into(),
    }
}

/// Refuses branch switches while a merge, rebase, cherry-pick, revert, or bisect is active.
pub(super) fn ensure_checkout_allowed(repo: &GitCliRepo) -> Result<(), GitError> {
    let op = detect_repo_op_state(repo);
    if op != super::super::commit::RepoOpState::Normal {
        return Err(GitError::CommandFailed {
            command: "git checkout",
            status: None,
            stderr: format!("cannot switch branch while {} is in progress", op.label()),
        });
    }
    Ok(())
}

/// Maps a branch-name validation issue to a structured Git command failure.
fn branch_name_error(issue: super::name::BranchNameIssue) -> GitError {
    GitError::CommandFailed {
        command: "git check-ref-format",
        status: None,
        stderr: format!("invalid branch name: {issue}"),
    }
}

/// Recognizes an explicit remote-tracking start point passed as full or short ref.
fn resolve_remote_start(repo: &GitCliRepo, start: &str) -> Result<Option<String>, GitError> {
    if start.starts_with("refs/remotes/") {
        return Ok(ref_exists(repo, start)?.then(|| start.to_owned()));
    }
    if start.starts_with("refs/") {
        return Ok(None);
    }
    let candidate = format!("refs/remotes/{start}");
    if ref_exists(repo, &candidate)? {
        Ok(Some(candidate))
    } else {
        Ok(None)
    }
}

/// Finds one unambiguous remote-tracking branch whose local name matches `name`.
fn find_tracking_remote_for_name(
    repo: &GitCliRepo,
    name: &str,
) -> Result<Option<String>, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["for-each-ref", "--format=%(refname)", "refs/remotes"]),
        None,
        None,
        "git for-each-ref",
    )?;
    let text = String::from_utf8_lossy(&output);
    let mut matches = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("refs/remotes/") else {
            continue;
        };
        let Some((remote, local)) = rest.split_once('/') else {
            continue;
        };
        if local == name && remote != "HEAD" && !remote.is_empty() {
            matches.push(format!("refs/remotes/{rest}"));
        }
    }
    if matches
        .iter()
        .any(|candidate| candidate.starts_with("refs/remotes/origin/"))
    {
        return Ok(matches
            .into_iter()
            .find(|candidate| candidate.starts_with("refs/remotes/origin/")));
    }
    Ok((matches.len() == 1).then(|| matches.remove(0)))
}
