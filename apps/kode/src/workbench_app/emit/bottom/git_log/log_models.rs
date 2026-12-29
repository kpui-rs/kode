// @author kongweiguang

//! Shared pure Wave 9 Git Log view-model types consumed by both controller and emitters.

use std::collections::BTreeSet;

use kode_git::{
    CommitDetails, CommitHandle, DiffCompareMode, GitLogCommit, GitLogFilter, GitRefEntry,
    GitRefKind, RepoOpState, StageCheckState,
};
use kode_core::i18n::ArgValue;

use crate::workbench_app::i18n::{tr, tr_args};

/// Sentinel route handle reserved exclusively for Virtual Row 0 (`CommitHandleMap` starts at `1`).
pub(crate) const VIRTUAL_UNCOMMITTED_HANDLE: CommitHandle = CommitHandle::new(0);

const MAX_FILTER_CANDIDATES: usize = 64;
const SECS_PER_DAY: i64 = 86_400;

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

/// Active filter dropdown popover inside the Git Log filter toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum GitLogFilterDropdown {
    #[default]
    None,
    Branch,
    Author,
    Date,
    Path,
}

impl GitLogFilterDropdown {
    /// Returns the localized chip label for this dropdown.
    pub(crate) fn label(self) -> String {
        match self {
            Self::None => String::new(),
            Self::Branch => tr("git-filter-branch"),
            Self::Author => tr("git-filter-author"),
            Self::Date => tr("git-filter-date"),
            Self::Path => tr("git-filter-path"),
        }
    }

    /// Returns `true` when any dropdown popover is currently open.
    pub(crate) const fn is_open(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Encodes this dropdown as a compact route payload.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::None => 0,
            Self::Branch => 1,
            Self::Author => 2,
            Self::Date => 3,
            Self::Path => 4,
        }
    }

    /// Decodes a route payload into a typed dropdown selector.
    #[allow(
        dead_code,
        reason = "Wired by Integration Owner when shared messages.rs adds Git Log dropdown route variants."
    )]
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::Branch),
            2 => Some(Self::Author),
            3 => Some(Self::Date),
            4 => Some(Self::Path),
            _ => None,
        }
    }
}

/// Built-in localized date range presets for the Date filter dropdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum DatePreset {
    #[default]
    All,
    Today,
    Last7Days,
    Last30Days,
    Last1Year,
}

impl DatePreset {
    /// Canonical dropdown display order.
    pub(crate) const ALL: [Self; 5] = [
        Self::All,
        Self::Today,
        Self::Last7Days,
        Self::Last30Days,
        Self::Last1Year,
    ];

    /// Returns the localized label shown inside the date dropdown and chip.
    pub(crate) fn label(self) -> String {
        match self {
            Self::All => tr("git-date-all"),
            Self::Today => tr("git-date-today"),
            Self::Last7Days => tr("git-date-7d"),
            Self::Last30Days => tr("git-date-30d"),
            Self::Last1Year => tr("git-date-1y"),
        }
    }

    /// Encodes this preset as a compact route payload.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::All => 0,
            Self::Today => 1,
            Self::Last7Days => 2,
            Self::Last30Days => 3,
            Self::Last1Year => 4,
        }
    }

    /// Computes the inclusive `YYYY-MM-DD` start date relative to `now_epoch_secs` (UTC).
    pub(crate) fn to_date_from(self, now_epoch_secs: i64) -> Option<String> {
        let days_back = match self {
            Self::All => return None,
            Self::Today => 0_i64,
            Self::Last7Days => 7_i64,
            Self::Last30Days => 30_i64,
            Self::Last1Year => 365_i64,
        };
        let target_secs = now_epoch_secs.saturating_sub(days_back.saturating_mul(SECS_PER_DAY));
        Some(format_epoch_date_utc(target_secs))
    }
}

/// Deduplicated candidate lists populating the 4 interactive Git Log filter dropdowns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FilterCandidates {
    pub(crate) branches: Vec<String>,
    pub(crate) authors: Vec<String>,
    pub(crate) date_presets: Vec<(DatePreset, Option<String>)>,
    pub(crate) paths: Vec<String>,
}

impl FilterCandidates {
    /// Builds bounded, sorted dropdown candidates from the loaded repository snapshot.
    pub(crate) fn build(
        refs: &[GitRefEntry],
        commits: &[GitLogCommit],
        selected_details: Option<&CommitDetails>,
        virtual_uncommitted: Option<&VirtualUncommittedRow>,
        now_epoch_secs: i64,
    ) -> Self {
        let mut branch_set = BTreeSet::new();
        for entry in refs {
            if entry.kind != GitRefKind::Head && !entry.name.trim().is_empty() {
                branch_set.insert(entry.name.clone());
            }
        }
        let mut author_set = BTreeSet::new();
        for commit in commits {
            if !commit.author.trim().is_empty() {
                author_set.insert(commit.author.clone());
            }
        }
        let mut path_set = BTreeSet::new();
        if let Some(details) = selected_details {
            for file in &details.files {
                if !file.path.trim().is_empty() {
                    path_set.insert(file.path.clone());
                }
            }
        }
        if let Some(uncommitted) = virtual_uncommitted {
            for file in &uncommitted.files {
                if !file.path.trim().is_empty() {
                    path_set.insert(file.path.clone());
                }
            }
        }
        let date_presets = DatePreset::ALL
            .into_iter()
            .map(|preset| (preset, preset.to_date_from(now_epoch_secs)))
            .collect();
        Self {
            branches: branch_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
            authors: author_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
            date_presets,
            paths: path_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
        }
    }
}

/// Counts active filter dimensions so UI chips and clear-filter cues stay accurate.
pub(crate) fn count_active_filters(filter: &GitLogFilter) -> usize {
    let mut count = 0_usize;
    if !filter.query.trim().is_empty() {
        count += 1;
    }
    if filter.branch.as_deref().is_some_and(|s| !s.is_empty()) {
        count += 1;
    }
    if filter.author.as_deref().is_some_and(|s| !s.is_empty()) {
        count += 1;
    }
    if filter.date_from.as_deref().is_some_and(|s| !s.is_empty())
        || filter.date_to.as_deref().is_some_and(|s| !s.is_empty())
    {
        count += 1;
    }
    if filter.path.as_deref().is_some_and(|s| !s.is_empty()) {
        count += 1;
    }
    count
}

/// Typed action offered by the Commit row right-click context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CommitMenuAction {
    CopyHash,
    CopyMessage,
    CreateBranchHere,
    Checkout,
    CherryPick,
    Revert,
    ResetMixed,
    ResetHard,
}

impl CommitMenuAction {
    /// Canonical display order inside the commit context menu.
    pub(crate) const ALL: [Self; 8] = [
        Self::CopyHash,
        Self::CopyMessage,
        Self::CreateBranchHere,
        Self::Checkout,
        Self::CherryPick,
        Self::Revert,
        Self::ResetMixed,
        Self::ResetHard,
    ];

    /// Returns the localized menu item label.
    pub(crate) fn label(self) -> String {
        match self {
            Self::CopyHash => tr("git-menu-copy-hash"),
            Self::CopyMessage => tr("git-menu-copy-msg"),
            Self::CreateBranchHere => tr("git-menu-branch-here"),
            Self::Checkout => tr("git-menu-checkout"),
            Self::CherryPick => tr("git-menu-cherry-pick"),
            Self::Revert => tr("git-menu-revert"),
            Self::ResetMixed => tr("git-menu-reset-mixed"),
            Self::ResetHard => tr("git-menu-reset-hard"),
        }
    }

    /// Returns `true` for destructive actions requiring explicit preflight confirmation.
    pub(crate) const fn is_destructive(self) -> bool {
        matches!(self, Self::ResetHard)
    }

    /// Encodes this menu action as a compact route payload.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::CopyHash => 0,
            Self::CopyMessage => 1,
            Self::CreateBranchHere => 2,
            Self::Checkout => 3,
            Self::CherryPick => 4,
            Self::Revert => 5,
            Self::ResetMixed => 6,
            Self::ResetHard => 7,
        }
    }
}

/// Active right-click context menu anchored to one validated commit row and `repo_gen`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommitContextMenuState {
    pub(crate) handle: CommitHandle,
    pub(crate) oid: String,
    pub(crate) short_oid: String,
    pub(crate) subject: String,
    pub(crate) repo_gen: u64,
    pub(crate) is_head: bool,
}

/// Preflight guard required before executing `git reset --hard`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DestructiveResetGuard {
    pub(crate) target_oid: String,
    pub(crate) short_oid: String,
    pub(crate) repo_gen: u64,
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

/// Formats a Unix UTC timestamp (seconds) as `YYYY-MM-DD` using Howard Hinnant's civil algorithm.
pub(crate) fn format_epoch_date_utc(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(SECS_PER_DAY);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}")
}
