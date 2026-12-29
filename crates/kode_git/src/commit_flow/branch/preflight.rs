// @author kongweiguang

//! Read-only checkout preflight using Git's own `read-tree -m -u -n` overwrite check.

use crate::git::command::{args, checked, run};
use crate::git::{GitCliRepo, GitError, GitStatusEntry};
use crate::redact::redact_text;

use super::checkout::{ensure_checkout_allowed, ensure_not_occupied, resolve_checkout_plan};
use super::list::{canonical_or_self, list_worktree_branches};

/// Result of asking Git and the editor whether a branch switch is safe to run directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutPreflight {
    target_full_ref: String,
    target_name: String,
    checkout_ref: String,
    is_remote_target: bool,
    already_current: bool,
    would_overwrite: Vec<String>,
    dirty_buffers: Vec<String>,
    git_detail: String,
    requires_prompt: bool,
    can_stash: bool,
}

impl CheckoutPreflight {
    /// Returns the local branch ref that would become `HEAD`.
    #[must_use]
    pub fn target_full_ref(&self) -> &str {
        &self.target_full_ref
    }

    /// Returns the local branch short name (for remote refs this is the derived local name).
    #[must_use]
    pub fn target_name(&self) -> &str {
        &self.target_name
    }

    /// Returns the ref used as the checkout source (remote ref when creating a tracking branch).
    #[must_use]
    pub fn checkout_ref(&self) -> &str {
        &self.checkout_ref
    }

    /// Returns `true` when the requested target was a remote-tracking branch.
    #[must_use]
    pub const fn is_remote_target(&self) -> bool {
        self.is_remote_target
    }

    /// Returns `true` when the target is already the checked-out branch.
    #[must_use]
    pub const fn already_current(&self) -> bool {
        self.already_current
    }

    /// Returns paths Git reported as overwritten by the switch.
    #[must_use]
    pub fn would_overwrite(&self) -> &[String] {
        &self.would_overwrite
    }

    /// Returns open kode buffers with unsaved edits at preflight time.
    #[must_use]
    pub fn dirty_buffers(&self) -> &[String] {
        &self.dirty_buffers
    }

    /// Returns the preserved redacted Git stderr explaining the overwrite refusal.
    #[must_use]
    pub fn git_detail(&self) -> &str {
        &self.git_detail
    }

    /// Returns `true` when the popup must ask the user before switching.
    #[must_use]
    pub const fn requires_prompt(&self) -> bool {
        self.requires_prompt
    }

    /// Returns `true` when the stash-and-switch recovery path is available.
    #[must_use]
    pub const fn can_stash(&self) -> bool {
        self.can_stash
    }
}

/// Asks Git what a checkout would overwrite and combines it with unsaved kode buffers.
///
/// Git's own two-way merge dry run (`read-tree -m -u -n HEAD <target>`) is authoritative for
/// tracked and untracked overwrite detection; for unborn repositories the target tree is
/// compared against staged/untracked paths. No index or worktree bytes are modified.
pub fn preflight_checkout(
    repo: &GitCliRepo,
    target: &str,
    dirty_open_paths: &[String],
) -> Result<CheckoutPreflight, GitError> {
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
    let dirty_buffers: Vec<String> = dirty_open_paths
        .iter()
        .map(|path| path.replace('\\', "/"))
        .map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty())
        .collect();
    if plan.already_current {
        return Ok(CheckoutPreflight {
            target_full_ref: plan.local_full_ref,
            target_name: plan.local_name,
            checkout_ref: plan.checkout_ref,
            is_remote_target: plan.is_remote_target,
            already_current: true,
            would_overwrite: Vec::new(),
            dirty_buffers,
            git_detail: String::new(),
            requires_prompt: false,
            can_stash: false,
        });
    }
    let (would_overwrite, git_detail, git_refused) = check_git_overwrite(repo, &plan.checkout_ref)?;
    let mut dirty_buffers = dirty_buffers;
    dirty_buffers.sort();
    dirty_buffers.dedup();
    let has_conflicts = repo.status().is_ok_and(|snapshot| {
        snapshot
            .entries()
            .iter()
            .any(|entry| matches!(entry, GitStatusEntry::Unmerged(_)))
    });
    let requires_prompt = git_refused || !would_overwrite.is_empty() || !dirty_buffers.is_empty();
    Ok(CheckoutPreflight {
        target_full_ref: plan.local_full_ref,
        target_name: plan.local_name,
        checkout_ref: plan.checkout_ref,
        is_remote_target: plan.is_remote_target,
        already_current: false,
        would_overwrite,
        dirty_buffers,
        git_detail,
        requires_prompt,
        can_stash: requires_prompt && !has_conflicts,
    })
}

/// Runs Git's dry-run two-way merge and parses any overwritten paths from stderr.
fn check_git_overwrite(
    repo: &GitCliRepo,
    target_ref: &str,
) -> Result<(Vec<String>, String, bool), GitError> {
    let head = repo.head_oid()?;
    if head.is_some() {
        let output = run(
            repo.worktree_dir(),
            &args(&["read-tree", "-m", "-u", "-n", "HEAD", target_ref]),
            None,
            None,
            "git read-tree",
        )?;
        if output.status.success() {
            return Ok((Vec::new(), String::new(), false));
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = redact_text(stderr.trim());
        let lower = detail.to_ascii_lowercase();
        let overwrite_markers = lower.contains("not uptodate")
            || lower.contains("would be overwritten")
            || lower.contains("cannot merge");
        if !overwrite_markers {
            return Err(GitError::CommandFailed {
                command: "git read-tree",
                status: output.status.code(),
                stderr: detail,
            });
        }
        let paths = extract_overwritten_paths(&detail);
        return Ok((paths, detail, true));
    }
    let tree_output = checked(
        repo.worktree_dir(),
        &args(&["ls-tree", "-r", "--name-only", "-z", target_ref]),
        None,
        None,
        "git ls-tree",
    )?;
    let target_paths: Vec<String> = String::from_utf8_lossy(&tree_output)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    let dirty_paths = status_dirty_paths(repo)?;
    let mut collisions = Vec::new();
    for dirty in &dirty_paths {
        if target_paths
            .iter()
            .any(|target| paths_conflict(dirty, target))
        {
            collisions.push(dirty.clone());
        }
    }
    collisions.sort();
    collisions.dedup();
    if collisions.is_empty() {
        return Ok((Vec::new(), String::new(), false));
    }
    let detail = format!(
        "Untracked working tree files would be overwritten by checkout: {}",
        collisions.join(", ")
    );
    Ok((collisions, detail, true))
}

/// Extracts quoted overwritten paths and listed paths from `read-tree` stderr.
fn extract_overwritten_paths(detail: &str) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let mut listing = false;
    for line in detail.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            listing = false;
            continue;
        }
        if trimmed
            .to_ascii_lowercase()
            .contains("would be overwritten")
        {
            listing = true;
        }
        let mut extracted = false;
        let mut rest = trimmed;
        while let Some(start) = rest.find('\'') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('\'') else {
                break;
            };
            let candidate = after[..end].trim();
            if !candidate.is_empty() && looks_like_path(candidate) {
                paths.push(candidate.replace('\\', "/"));
                extracted = true;
            }
            rest = &after[end + 1..];
        }
        if !extracted
            && listing
            && !trimmed.starts_with("error:")
            && !trimmed.starts_with("warning:")
            && !trimmed.starts_with("hint:")
            && !trimmed.contains(':')
        {
            paths.push(trimmed.replace('\\', "/"));
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

/// Heuristically distinguishes a path token from prose such as "Entry" or "file".
fn looks_like_path(candidate: &str) -> bool {
    !matches!(candidate, "Entry" | "file" | "HEAD" | "index")
}

/// Returns dirty worktree/index paths for unborn repositories via porcelain v1 `-z`.
fn status_dirty_paths(repo: &GitCliRepo) -> Result<Vec<String>, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["status", "--porcelain=v1", "-z", "--untracked-files=all"]),
        None,
        None,
        "git status",
    )?;
    let raw = String::from_utf8_lossy(&output);
    let mut paths = Vec::new();
    let mut iter = raw.split('\0');
    while let Some(entry) = iter.next() {
        if entry.len() < 4 {
            continue;
        }
        let code = &entry[..2];
        paths.push(entry[3..].replace('\\', "/"));
        if code.starts_with('R') || code.starts_with('C') {
            let _ = iter.next();
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// Reports whether two paths collide directly or through a file/directory relationship.
fn paths_conflict(left: &str, right: &str) -> bool {
    left == right
        || left
            .strip_prefix(right)
            .is_some_and(|rest| rest.starts_with('/'))
        || right
            .strip_prefix(left)
            .is_some_and(|rest| rest.starts_with('/'))
}
