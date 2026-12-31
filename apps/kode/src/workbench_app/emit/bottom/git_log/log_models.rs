// @author kongweiguang

//! Shared pure Wave 9 Git Log view-model types consumed by both controller and emitters.

mod filter_models;
mod branch_models;
mod commit_models;
mod stash_models;

use std::path::PathBuf;

pub(crate) use self::filter_models::{
    DatePreset, FilterCandidateContext, FilterCandidates, GitLogFilterDropdown,
    count_active_filters, format_filter_chip_label,
};
#[cfg(test)]
pub(crate) use self::filter_models::top_level_folder;
pub(crate) use self::branch_models::{
    BranchDeleteConfirmState, BranchMenuAction, BranchMenuState, GitLogSortOrder, TagPromptState,
};
#[cfg(test)]
pub(crate) use self::branch_models::format_epoch_iso_utc;
pub(crate) use self::commit_models::{
    CommitContextMenuState, CommitMenuAction, ResetBranchModalState, ResetMode, RewordPromptState,
};
pub(crate) use self::stash_models::{
    StashDialogMode, StashModalState, StashPreviewFile, StashPreviewState,
};

use kode_core::i18n::ArgValue;
use kode_git::{CommitHandle, DiffCompareMode, RepoOpState, StageCheckState};

use crate::workbench_app::i18n::{tr, tr_args};

/// Sentinel route handle reserved exclusively for Virtual Row 0 (`CommitHandleMap` starts at `1`).
pub(crate) const VIRTUAL_UNCOMMITTED_HANDLE: CommitHandle = CommitHandle::new(0);

/// One uncommitted file entry derived from a live porcelain v2 status snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VirtualUncommittedFile {
    pub(crate) path: String,
    pub(crate) badge: &'static str,
    pub(crate) stage_state: StageCheckState,
    pub(crate) is_untracked: bool,
    pub(crate) is_deleted: bool,
    pub(crate) is_conflict: bool,
}

/// Diff request produced when clicking a file under Virtual Row 0.
#[allow(
    dead_code,
    reason = "Consumed by Integration Owner when wiring Virtual Row 0 file clicks to open working-tree diffs."
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkingTreeDiffRequest {
    pub(crate) path: String,
    pub(crate) repo_gen: u64,
    pub(crate) compare_mode: DiffCompareMode,
}

/// Immutable `repo_gen`-fenced summary powering Virtual Row 0 (uncommitted changes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VirtualUncommittedRow {
    pub(crate) repo_gen: u64,
    pub(crate) total_files: usize,
    pub(crate) staged_count: usize,
    pub(crate) unstaged_count: usize,
    pub(crate) untracked_count: usize,
    pub(crate) conflict_count: usize,
    pub(crate) files: Vec<VirtualUncommittedFile>,
}

impl VirtualUncommittedRow {
    /// Builds a fenced Virtual Row 0 snapshot from normalized uncommitted files.
    pub(crate) fn from_files(repo_gen: u64, files: Vec<VirtualUncommittedFile>) -> Option<Self> {
        if files.is_empty() {
            return None;
        }
        let (mut staged_count, mut unstaged_count, mut untracked_count, mut conflict_count) =
            (0_usize, 0_usize, 0_usize, 0_usize);
        for file in &files {
            if file.is_conflict || file.stage_state == StageCheckState::Conflict {
                conflict_count = conflict_count.saturating_add(1);
            } else if file.is_untracked {
                untracked_count = untracked_count.saturating_add(1);
            } else {
                match file.stage_state {
                    StageCheckState::FullyStaged => staged_count = staged_count.saturating_add(1),
                    StageCheckState::PartiallyStaged => {
                        staged_count = staged_count.saturating_add(1);
                        unstaged_count = unstaged_count.saturating_add(1);
                    }
                    StageCheckState::Unstaged => unstaged_count = unstaged_count.saturating_add(1),
                    StageCheckState::Conflict => conflict_count = conflict_count.saturating_add(1),
                    _ => unstaged_count = unstaged_count.saturating_add(1),
                }
            }
        }
        let total_files = files.len();
        Some(Self {
            repo_gen,
            total_files,
            staged_count,
            unstaged_count,
            untracked_count,
            conflict_count,
            files,
        })
    }

    /// Returns the display title for Virtual Row 0.
    pub(crate) fn summary_label(&self) -> String {
        tr("git-uncommitted-label")
    }

    /// Returns a compact live count badge (highlighting conflicts when present).
    #[cfg(test)]
    pub(crate) fn count_badge(&self) -> String {
        if self.conflict_count > 0 {
            format!("{} ({}!)", self.total_files, self.conflict_count)
        } else {
            self.total_files.to_string()
        }
    }

    /// Validates that a UI action matches the snapshot generation that emitted Virtual Row 0.
    #[allow(
        dead_code,
        reason = "Consumed by Integration Owner when wiring Virtual Row 0 file clicks to open working-tree diffs."
    )]
    pub(crate) fn validate_repo_gen(&self, expected_gen: u64) -> Result<(), String> {
        if self.repo_gen != expected_gen {
            return Err(tr_args(
                "git-uncommitted-stale",
                &[
                    ("expected", ArgValue::Int(expected_gen as i64)),
                    ("current", ArgValue::Int(self.repo_gen as i64)),
                ],
            ));
        }
        Ok(())
    }

    /// Produces a working-tree diff request for one file row under Virtual Row 0.
    #[allow(
        dead_code,
        reason = "Consumed by Integration Owner when wiring Virtual Row 0 file clicks to open working-tree diffs."
    )]
    pub(crate) fn diff_request_for(&self, file_index: usize) -> Option<WorkingTreeDiffRequest> {
        let file = self.files.get(file_index)?;
        let compare_mode = match file.stage_state {
            StageCheckState::FullyStaged => DiffCompareMode::HeadVsIndex,
            _ => DiffCompareMode::IndexVsWorktree,
        };
        Some(WorkingTreeDiffRequest {
            path: file.path.clone(),
            repo_gen: self.repo_gen,
            compare_mode,
        })
    }

    /// Returns the paths of all currently unmerged conflict files in this snapshot.
    pub(crate) fn conflict_paths(&self) -> Vec<String> {
        self.files
            .iter()
            .filter(|file| file.is_conflict || file.stage_state == StageCheckState::Conflict)
            .map(|file| file.path.clone())
            .collect()
    }
}

/// Preflight guard required before executing `git reset --hard`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DestructiveResetGuard {
    pub(crate) target_oid: String,
    pub(crate) short_oid: String,
    pub(crate) repo_gen: u64,
    pub(crate) repo_root: PathBuf,
    pub(crate) affected_paths: Vec<String>,
    pub(crate) untracked_paths: Vec<String>,
    pub(crate) backup_note: String,
    pub(crate) confirmed: bool,
}

/// First-class conflict/multi-step operation banner exposing Continue and Abort controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RepoOpBannerModel {
    pub(crate) op_state: RepoOpState,
    pub(crate) title: String,
    pub(crate) conflict_paths: Vec<String>,
    pub(crate) can_continue: bool,
    pub(crate) can_abort: bool,
    pub(crate) continue_label: String,
    pub(crate) abort_label: String,
}

impl RepoOpBannerModel {
    /// Builds a Continue/Abort banner when `op_state` is non-normal, otherwise `None`.
    pub(crate) fn from_repo_state(op_state: RepoOpState, conflict_paths: Vec<String>) -> Option<Self> {
        if op_state.is_normal() {
            return None;
        }
        let (name_k, cont_k, abort_k) = match op_state {
            RepoOpState::Merge => ("git-op-merge-name", "git-op-merge-continue", "git-op-merge-abort"),
            RepoOpState::Rebase => ("git-op-rebase-name", "git-op-rebase-continue", "git-op-rebase-abort"),
            RepoOpState::CherryPick => ("git-op-cherry-name", "git-op-cherry-continue", "git-op-cherry-abort"),
            RepoOpState::Revert => ("git-op-revert-name", "git-op-revert-continue", "git-op-revert-abort"),
            RepoOpState::Bisect => ("git-op-bisect-name", "git-op-continue-generic", "git-op-abort-generic"),
            RepoOpState::ApplyMailbox => ("git-op-am-name", "git-op-am-continue", "git-op-am-abort"),
            _ => ("", "git-op-continue-generic", "git-op-abort-generic"),
        };
        let name = if name_k.is_empty() { op_state.label().to_owned() } else { tr(name_k) };
        let (continue_label, abort_label) = (tr(cont_k), tr(abort_k));
        let can_continue = conflict_paths.is_empty() && !matches!(op_state, RepoOpState::Bisect);
        let can_abort = !matches!(op_state, RepoOpState::Bisect);
        let title = if conflict_paths.is_empty() {
            tr_args("git-banner-clear", &[("name", ArgValue::Str(&name))])
        } else {
            tr_args("git-banner-conflicts", &[("name", ArgValue::Str(&name)), ("count", ArgValue::Int(conflict_paths.len() as i64))])
        };
        Some(Self { op_state, title, conflict_paths, can_continue, can_abort, continue_label, abort_label })
    }
}
