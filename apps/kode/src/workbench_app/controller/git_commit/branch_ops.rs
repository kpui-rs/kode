// @author kongweiguang

//! Branch delete and merge preflight validators and checked execution helpers.

use kode_core::i18n::ArgValue;
use kode_git::{BranchEntry, BranchList, RepoOpState, detect_repo_op_state};

mod controller;
pub(crate) mod flow;
mod sync;
#[cfg(test)]
mod tests;
pub(crate) mod types;
pub(crate) mod ui;
pub(crate) mod actions;
pub(crate) use self::actions as w22_actions;
pub(crate) mod exec;
pub(crate) mod safety;

pub(crate) use self::flow::{
    consume_commit_first_choice, consume_stash_switch_choice, dismiss_branch_error,
    reduce_cancel_new_branch, reduce_checkout_branch, reduce_confirm_new_branch,
    reduce_focus_branch_filter, reduce_push_current, reduce_toggle_new_branch_checkout,
    reduce_toggle_new_branch_input, reduce_update_project, retry_branch_operation,
};
pub(crate) use self::sync::{apply_pending_branch_flow, resume_checkout_after_commit};
pub(crate) use self::ui::BranchFlowUi;

use super::super::KodeWorkbench;
use crate::workbench_app::i18n::{tr, tr_args};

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

/// Outcome of dispatching or validating a local branch merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MergeOutcome {
    #[allow(dead_code, reason = "Retained for exhaustive reducer compatibility")]
    AlreadyUpToDate,
    Merged {
        summary: String,
    },
    #[allow(
        dead_code,
        reason = "Conflicts are surfaced asynchronously via wakeup banner"
    )]
    Conflict {
        paths: Vec<String>,
    },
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
            reject_reason: Some(tr_args(
                "git-branch-not-found",
                &[("branch", ArgValue::Str(trimmed))],
            )),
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
            reject_reason: Some(tr_args(
                "git-branch-delete-current",
                &[("branch", ArgValue::Str(entry.name()))],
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
            reject_reason: Some(tr_args(
                "git-branch-delete-worktree",
                &[("branch", ArgValue::Str(entry.name()))],
            )),
        };
    }
    let warning = (!is_merged).then(|| {
        tr_args(
            "git-branch-delete-unmerged-warn",
            &[("branch", ArgValue::Str(entry.name()))],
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
            reject_reason: Some(tr_args(
                "git-branch-merge-busy",
                &[("op", ArgValue::Str(repo_op_state.label()))],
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
            reject_reason: Some(tr_args(
                "git-branch-merge-not-found",
                &[("branch", ArgValue::Str(trimmed))],
            )),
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
            reject_reason: Some(tr_args(
                "git-branch-merge-self",
                &[("branch", ArgValue::Str(trimmed))],
            )),
        };
    }
    let warning = has_dirty_changes.then(|| tr("git-branch-merge-dirty-warn"));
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

impl KodeWorkbench {
    /// Runs non-blocking preflight checks before deleting a local branch using cached merge info.
    pub(crate) fn preflight_delete_branch(&self, name: &str) -> BranchDeletePreflight {
        let branches = self.git.branches();
        let merged = branches
            .local()
            .iter()
            .find(|entry| entry.name() == name.trim() || entry.full_ref() == name.trim())
            .is_some_and(|entry| self.git_log.is_ref_merged_cached(entry.full_ref()));
        validate_branch_delete(branches, name, merged)
    }

    /// Dispatches a non-blocking local branch delete after passing preflight checks.
    pub(crate) fn delete_branch_checked(
        &mut self,
        name: &str,
        force: bool,
    ) -> Result<String, String> {
        let preflight = self.preflight_delete_branch(name);
        if !preflight.allowed {
            return Err(preflight
                .reject_reason
                .unwrap_or_else(|| tr("git-branch-delete-rejected")));
        }
        if !preflight.is_merged && !force {
            return Err(preflight
                .warning
                .unwrap_or_else(|| tr("git-branch-delete-unmerged-confirm")));
        }
        if self.git.repo().is_none() {
            return Err(tr("git-repo-unavailable"));
        }
        self.git_log
            .spawn_branch_delete(preflight.branch.clone(), force)?;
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

    /// Dispatches a non-blocking local branch merge into `HEAD` after preflight validation.
    pub(crate) fn merge_branch_checked(&mut self, source: &str) -> Result<MergeOutcome, String> {
        let preflight = self.preflight_merge_branch(source);
        if !preflight.allowed {
            return Err(preflight
                .reject_reason
                .unwrap_or_else(|| tr("git-branch-merge-rejected")));
        }
        if self.git.repo().is_none() {
            return Err(tr("git-repo-unavailable"));
        }
        let branch = preflight.source_branch;
        self.git_log.spawn_branch_merge(branch.clone())?;
        Ok(MergeOutcome::Merged {
            summary: tr_args("git-branch-merging", &[("branch", ArgValue::Str(&branch))]),
        })
    }
}
