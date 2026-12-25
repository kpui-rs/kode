// @author kongweiguang

//! Branch delete and merge preflight validators and checked execution helpers.

#![allow(
    dead_code,
    reason = "Exposed for Wave 9 Integration Owner wiring into shared messages.rs and controller.rs."
)]

use std::process::Command;

use kode_git::{
    BranchEntry, BranchList, GitCliRepo, RepoOpState, StageCheckState, detect_repo_op_state,
};

use super::super::KodeWorkbench;

/// Preflight validation report produced before deleting a branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchDeletePreflight {
    pub(crate) branch: String,
    pub(crate) full_ref: String,
    pub(crate) is_current: bool,
    pub(crate) occupied_by_other_worktree: bool,
    pub(crate) is_merged: bool,
    pub(crate) allowed: bool,
    pub(crate) warning: Option<String>,
    pub(crate) reject_reason: Option<String>,
}

/// Preflight validation report produced before merging `source_branch` into `HEAD`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchMergePreflight {
    pub(crate) source_branch: String,
    pub(crate) target_branch: Option<String>,
    pub(crate) repo_op_state: RepoOpState,
    pub(crate) has_dirty_changes: bool,
    pub(crate) allowed: bool,
    pub(crate) warning: Option<String>,
    pub(crate) reject_reason: Option<String>,
}

/// Outcome of executing a preflight-validated local branch merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MergeOutcome {
    AlreadyUpToDate,
    Merged { summary: String },
    Conflict { paths: Vec<String> },
}

/// Validates whether deleting `name` is safe given the current `BranchList` and merge check.
pub(crate) fn validate_branch_delete(
    branches: &BranchList,
    name: &str,
    is_merged: bool,
) -> BranchDeletePreflight {
    let trimmed = name.trim();
    let local_entry: Option<&BranchEntry> = branches
        .local()
        .iter()
        .find(|entry| entry.name() == trimmed || entry.full_ref() == trimmed);
    let Some(entry) = local_entry else {
        return BranchDeletePreflight {
            branch: trimmed.to_owned(),
            full_ref: String::new(),
            is_current: false,
            occupied_by_other_worktree: false,
            is_merged: false,
            allowed: false,
            warning: None,
            reject_reason: Some(format!("未找到本地分支 '{trimmed}'")),
        };
    };
    if entry.is_current() {
        return BranchDeletePreflight {
            branch: entry.name().to_owned(),
            full_ref: entry.full_ref().to_owned(),
            is_current: true,
            occupied_by_other_worktree: false,
            is_merged,
            allowed: false,
            warning: None,
            reject_reason: Some(format!(
                "不能删除当前检出的分支 '{}'，请先切换到其他分支",
                entry.name()
            )),
        };
    }
    if entry.occupied_by_other_worktree() {
        return BranchDeletePreflight {
            branch: entry.name().to_owned(),
            full_ref: entry.full_ref().to_owned(),
            is_current: false,
            occupied_by_other_worktree: true,
            is_merged,
            allowed: false,
            warning: None,
            reject_reason: Some(format!(
                "分支 '{}' 正被其他 Worktree 占用，无法删除",
                entry.name()
            )),
        };
    }
    let warning = (!is_merged).then(|| {
        format!(
            "分支 '{}' 尚未合并到当前 HEAD，删除可能导致提交不可达",
            entry.name()
        )
    });
    BranchDeletePreflight {
        branch: entry.name().to_owned(),
        full_ref: entry.full_ref().to_owned(),
        is_current: false,
        occupied_by_other_worktree: false,
        is_merged,
        allowed: true,
        warning,
        reject_reason: None,
    }
}

/// Validates whether merging `source` into the current `HEAD` branch is allowed.
pub(crate) fn validate_branch_merge(
    branches: &BranchList,
    source: &str,
    repo_op_state: RepoOpState,
    has_dirty_changes: bool,
) -> BranchMergePreflight {
    let trimmed = source.trim();
    let target_branch = branches.current_branch().map(str::to_owned);
    if !repo_op_state.is_normal() {
        return BranchMergePreflight {
            source_branch: trimmed.to_owned(),
            target_branch,
            repo_op_state,
            has_dirty_changes,
            allowed: false,
            warning: None,
            reject_reason: Some(format!(
                "当前正在进行 {}，请先继续或中止后再合并分支",
                repo_op_state.label()
            )),
        };
    }
    let exists = branches
        .local()
        .iter()
        .chain(branches.remote().iter())
        .any(|entry| entry.name() == trimmed || entry.full_ref() == trimmed);
    if !exists {
        return BranchMergePreflight {
            source_branch: trimmed.to_owned(),
            target_branch,
            repo_op_state,
            has_dirty_changes,
            allowed: false,
            warning: None,
            reject_reason: Some(format!("未找到待合并分支 '{trimmed}'")),
        };
    }
    if target_branch.as_deref() == Some(trimmed) {
        return BranchMergePreflight {
            source_branch: trimmed.to_owned(),
            target_branch,
            repo_op_state,
            has_dirty_changes,
            allowed: false,
            warning: None,
            reject_reason: Some(format!("不能将分支 '{trimmed}' 合并到其自身")),
        };
    }
    let warning = has_dirty_changes
        .then(|| "工作区存在未提交更改，合并前建议先提交或暂存以避免冲突覆盖".to_owned());
    BranchMergePreflight {
        source_branch: trimmed.to_owned(),
        target_branch,
        repo_op_state,
        has_dirty_changes,
        allowed: true,
        warning,
        reject_reason: None,
    }
}

/// Returns whether `branch_ref` is an ancestor of `HEAD` (already merged).
fn is_branch_merged_into_head(repo: &GitCliRepo, full_ref: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo.worktree_dir())
        .args(["merge-base", "--is-ancestor", full_ref, "HEAD"])
        .status()
        .is_ok_and(|status| status.success())
}

impl KodeWorkbench {
    /// Runs live preflight checks before deleting a local branch.
    pub(crate) fn preflight_delete_branch(&self, name: &str) -> BranchDeletePreflight {
        let branches = self.git.branches();
        let merged =
            self.git
                .repo()
                .zip(
                    branches.local().iter().find(|entry| {
                        entry.name() == name.trim() || entry.full_ref() == name.trim()
                    }),
                )
                .is_some_and(|(repo, entry)| is_branch_merged_into_head(repo, entry.full_ref()));
        validate_branch_delete(branches, name, merged)
    }

    /// Deletes a local branch after passing preflight (`force` required for unmerged branches).
    pub(crate) fn delete_branch_checked(
        &mut self,
        name: &str,
        force: bool,
    ) -> Result<String, String> {
        let preflight = self.preflight_delete_branch(name);
        if !preflight.allowed {
            return Err(preflight
                .reject_reason
                .unwrap_or_else(|| "分支删除被拒绝".to_owned()));
        }
        if !preflight.is_merged && !force {
            return Err(preflight
                .warning
                .unwrap_or_else(|| "分支尚未合并，需显式确认强制删除".to_owned()));
        }
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let flag = if force { "-D" } else { "-d" };
        let out = Command::new("git")
            .arg("-C")
            .arg(repo.worktree_dir())
            .args(["branch", flag, &preflight.branch])
            .output()
            .map_err(|error| format!("git branch {flag} failed to start: {error}"))?;
        if !out.status.success() {
            let stderr =
                kode_git::redact_sensitive_text(String::from_utf8_lossy(&out.stderr).trim());
            return Err(format!("删除分支失败: {stderr}"));
        }
        self.refresh_git_state();
        Ok(preflight.branch)
    }

    /// Runs live preflight checks before merging a branch into `HEAD`.
    pub(crate) fn preflight_merge_branch(&self, source: &str) -> BranchMergePreflight {
        let op_state = self
            .git
            .repo()
            .map(detect_repo_op_state)
            .unwrap_or(RepoOpState::Normal);
        let has_dirty = !self.git.commit_entries().is_empty();
        validate_branch_merge(self.git.branches(), source, op_state, has_dirty)
    }

    /// Merges `source` into `HEAD` after preflight validation, surfacing conflicts clearly.
    pub(crate) fn merge_branch_checked(&mut self, source: &str) -> Result<MergeOutcome, String> {
        let preflight = self.preflight_merge_branch(source);
        if !preflight.allowed {
            return Err(preflight
                .reject_reason
                .unwrap_or_else(|| "分支合并被拒绝".to_owned()));
        }
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let out = Command::new("git")
            .arg("-C")
            .arg(repo.worktree_dir())
            .args(["merge", "--no-edit", &preflight.source_branch])
            .output()
            .map_err(|error| format!("git merge failed to start: {error}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let stderr = kode_git::redact_sensitive_text(String::from_utf8_lossy(&out.stderr).trim());
        self.refresh_git_state();
        if out.status.success() {
            if stdout.contains("Already up to date") {
                return Ok(MergeOutcome::AlreadyUpToDate);
            }
            return Ok(MergeOutcome::Merged { summary: stdout });
        }
        let conflicts: Vec<String> = self
            .git
            .commit_entries()
            .iter()
            .filter(|entry| entry.stage_state() == StageCheckState::Conflict)
            .map(|entry| entry.path().to_owned())
            .collect();
        if !conflicts.is_empty() {
            return Ok(MergeOutcome::Conflict { paths: conflicts });
        }
        Err(if stderr.is_empty() {
            "合并分支失败".to_owned()
        } else {
            format!("合并分支失败: {stderr}")
        })
    }
}
