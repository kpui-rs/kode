// @author kongweiguang
#![deny(unsafe_code)]

//! Synchronous Git execution helpers invoked by Wave 22 branch actions and background threads.

use std::path::Path;

use kode_buffer::DocumentRevision;
use kode_git::git::isolation::{GitCommandIsolation, GitOpKind};
use kode_git::{
    DiffCompareMode, DiffDocument, GitCliRepo, RepositoryRevision, add_worktree, diff_branches,
    redact_sensitive_text,
};

/// Builds a side-by-side `DiffDocument` from `git diff --no-ext-diff current...target`.
pub(crate) fn build_branch_compare_doc(
    repo: &GitCliRepo,
    current: &str,
    target: &str,
) -> Result<(DiffDocument, usize), String> {
    let unified = diff_branches(repo, current, target).map_err(|err| err.to_string())?;
    let mut old_lines = Vec::new();
    let mut new_lines = Vec::new();
    let mut changed = 0_usize;
    for line in unified.lines() {
        if line.starts_with("+++") || line.starts_with("---") || line.starts_with("index ") {
            continue;
        }
        if line.starts_with("diff --git ") || line.starts_with("@@ ") {
            old_lines.push(line);
            new_lines.push(line);
        } else if let Some(rest) = line.strip_prefix('-') {
            old_lines.push(rest);
            changed = changed.saturating_add(1);
        } else if let Some(rest) = line.strip_prefix('+') {
            new_lines.push(rest);
            changed = changed.saturating_add(1);
        } else {
            let text = line.strip_prefix(' ').unwrap_or(line);
            old_lines.push(text);
            new_lines.push(text);
        }
    }
    let label = format!("{current} ↔ {target}");
    let doc = DiffDocument::compute(
        1,
        label,
        DiffCompareMode::HeadVsWorktree,
        &old_lines.join("\n"),
        &new_lines.join("\n"),
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .map_err(|err| err.to_string())?;
    Ok((doc, changed))
}

/// Checks out a branch, tag, or commit revision on `repo_root`.
///
/// Branches use `checkout_branch` so tracking and worktree-occupancy checks stay enforced;
/// tags and raw commit OIDs fall back to `git checkout --detach` because `git switch`
/// intentionally rejects non-branch revisions unless `--detach` is requested.
pub(crate) fn execute_checkout_ref(repo_root: &Path, target: &str) -> Result<(), String> {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err("invalid tag, branch, or revision".to_owned());
    }
    let repo = GitCliRepo::open(repo_root).map_err(|err| err.to_string())?;
    if kode_git::commit_flow::checkout_branch(&repo, trimmed).is_ok() {
        return Ok(());
    }
    let output = GitCommandIsolation::build_command(
        GitOpKind::WorktreeMutating,
        &repo,
        false,
        ["checkout", "--detach", trimmed],
    )
    .map_err(|err| err.to_string())?
    .output()
    .map_err(|err| err.to_string())?;
    if !output.status.success() {
        let stderr = redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
        return Err(if stderr.is_empty() {
            format!("git checkout {trimmed} failed")
        } else {
            stderr
        });
    }
    Ok(())
}

/// Executes `git worktree add` on `repo_root`.
pub(crate) fn execute_add_worktree(
    repo_root: &Path,
    target_path: &Path,
    branch: &str,
    create_branch: bool,
) -> Result<(), String> {
    let repo = GitCliRepo::open(repo_root).map_err(|err| err.to_string())?;
    add_worktree(&repo, target_path, branch, create_branch).map_err(|err| err.to_string())
}

/// Executes `git branch -m -- <old_name> <new_name>` on `repo_root`.
pub(crate) fn execute_rename_branch(
    repo_root: &Path,
    old_name: &str,
    new_name: &str,
) -> Result<(), String> {
    let repo = GitCliRepo::open(repo_root).map_err(|err| err.to_string())?;
    let output = GitCommandIsolation::build_command(
        GitOpKind::LocalWrite,
        &repo,
        false,
        ["branch", "-m", "--", old_name, new_name],
    )
    .map_err(|err| err.to_string())?
    .output()
    .map_err(|err| err.to_string())?;
    if !output.status.success() {
        let stderr = redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
        return Err(if stderr.is_empty() {
            "git branch -m failed".to_owned()
        } else {
            stderr
        });
    }
    Ok(())
}

/// Resolves the push remote configured for `branch` (falling back to `origin`).
fn resolve_branch_remote(repo: &GitCliRepo, branch: &str) -> String {
    let key = format!("branch.{branch}.remote");
    let output = GitCommandIsolation::build_command(
        GitOpKind::ReadOnly,
        repo,
        false,
        ["config", "--get", &key],
    )
    .ok()
    .and_then(|mut cmd| cmd.output().ok());
    if let Some(out) = output
        && out.status.success()
    {
        let remote = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !remote.is_empty() {
            return remote;
        }
    }
    "origin".to_owned()
}

/// Executes `git push -- <remote> refs/heads/<branch>:refs/heads/<branch>` on `repo_root`.
pub(crate) fn execute_branch_push(repo_root: &Path, branch: &str) -> Result<String, String> {
    let repo = GitCliRepo::open(repo_root).map_err(|err| err.to_string())?;
    let remote = resolve_branch_remote(&repo, branch);
    let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
    let output = GitCommandIsolation::build_command(
        GitOpKind::Remote,
        &repo,
        true,
        ["push", "--", &remote, &refspec],
    )
    .map_err(|err| err.to_string())?
    .output()
    .map_err(|err| err.to_string())?;
    if !output.status.success() {
        let stderr = redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
        return Err(if stderr.is_empty() {
            format!("git push {remote} {branch} failed")
        } else {
            stderr
        });
    }
    Ok(format!("{remote}/{branch}"))
}
