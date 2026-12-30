// @author kongweiguang

//! Tri-state Git staging model, preflight-checked commits, oid-bound pushes, updates, and branches.

mod branch;
mod commit;
pub mod reflog;
#[cfg(test)]
mod regression_tests;
mod remote;
pub mod safety;
#[cfg(test)]
mod safety_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;

use crate::git::{GitCliRepo, GitError, GitStatusEntry};

pub use self::branch::{
    BranchEntry, BranchList, BranchNameIssue, CheckoutPreflight, CreateBranchOutcome,
    PushBranchOutcome, PushPreviewPlan, StashSwitchOutcome, UpdateBranchOutcome,
    build_push_preview, checkout_branch, create_branch, create_branch_planned, fetch_prune,
    list_branches, preflight_checkout, push_branch_checked, stash_and_switch_branch,
    update_branch_ff_only, validate_branch_name,
};
pub use self::commit::{
    CommitMode, CommitPreflightSnapshot, CommitResult, RepoOpState, capture_commit_preflight,
    commit_checked, commit_checked_with_hooks, detect_repo_op_state,
};
pub use self::remote::{
    PushOutcome, UpdateOutcome, push_commit_oid, resolve_default_push_target, update_project,
};

/// Real Git index tri-state representation for a file or aggregated folder subtree.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StageCheckState {
    /// Entry has only unstaged or untracked changes (`☐`).
    Unstaged,
    /// Entry has all changes staged in the index with a clean worktree side (`☑`).
    FullyStaged,
    /// Entry has both staged and unstaged changes (`◩`).
    PartiallyStaged,
    /// Entry has unmerged index conflicts (`!`, bulk check disabled).
    Conflict,
}

impl StageCheckState {
    /// Returns the compact visual checkbox glyph for this state.
    #[must_use]
    pub const fn glyph(self) -> &'static str {
        match self {
            Self::Unstaged => "☐",
            Self::FullyStaged => "☑",
            Self::PartiallyStaged => "◩",
            Self::Conflict => "!",
        }
    }
}

/// One changed path annotated with its real Git index tri-state and badge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeTreeEntry {
    path: String,
    badge: &'static str,
    stage_state: StageCheckState,
    is_untracked: bool,
    is_deleted: bool,
    is_added: bool,
}

impl ChangeTreeEntry {
    /// Returns the worktree-relative forward-slash path.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the compact status badge (`A`, `M`, `D`, `R`, `C`, `?`, `!`).
    #[must_use]
    pub const fn badge(&self) -> &'static str {
        self.badge
    }

    /// Returns the exact index tri-state for this file.
    #[must_use]
    pub const fn stage_state(&self) -> StageCheckState {
        self.stage_state
    }

    /// Returns `true` when this entry is untracked in the index.
    #[must_use]
    pub const fn is_untracked(&self) -> bool {
        self.is_untracked
    }

    /// Returns `true` when this entry represents a deletion on either side.
    #[must_use]
    pub const fn is_deleted(&self) -> bool {
        self.is_deleted
    }

    /// Returns `true` when this entry is newly added or untracked.
    #[must_use]
    pub const fn is_added(&self) -> bool {
        self.is_added
    }

    /// Returns `true` when this entry carries staged index changes.
    #[must_use]
    pub const fn has_staged_changes(&self) -> bool {
        matches!(
            self.stage_state,
            StageCheckState::FullyStaged | StageCheckState::PartiallyStaged
        )
    }
}

/// Aggregated counts and tri-state for a folder prefix across all descendants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderStateSummary {
    state: StageCheckStateDefault,
    total: usize,
    fully_staged: usize,
    unstaged: usize,
    partially_staged: usize,
    conflicts: usize,
}

/// Internal defaultable wrapper keeping `StageCheckState` explicit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum StageCheckStateDefault {
    #[default]
    Unstaged,
    FullyStaged,
    PartiallyStaged,
    Conflict,
}

impl FolderStateSummary {
    /// Returns the aggregated tri-state across every descendant file (including collapsed ones).
    #[must_use]
    pub const fn state(self) -> StageCheckState {
        match self.state {
            StageCheckStateDefault::Unstaged => StageCheckState::Unstaged,
            StageCheckStateDefault::FullyStaged => StageCheckState::FullyStaged,
            StageCheckStateDefault::PartiallyStaged => StageCheckState::PartiallyStaged,
            StageCheckStateDefault::Conflict => StageCheckState::Conflict,
        }
    }

    /// Returns total descendant changed files in this folder.
    #[must_use]
    pub const fn total(self) -> usize {
        self.total
    }

    /// Returns count of descendants that are fully staged.
    #[must_use]
    pub const fn fully_staged(self) -> usize {
        self.fully_staged
    }

    /// Returns count of descendants that are unstaged.
    #[must_use]
    pub const fn unstaged(self) -> usize {
        self.unstaged
    }

    /// Returns count of descendants that are partially staged.
    #[must_use]
    pub const fn partially_staged(self) -> usize {
        self.partially_staged
    }

    /// Returns count of descendants with unmerged conflicts.
    #[must_use]
    pub const fn conflicts(self) -> usize {
        self.conflicts
    }

    /// Incorporates one descendant file's state into this summary.
    fn record(&mut self, state: StageCheckState) {
        self.total = self.total.saturating_add(1);
        match state {
            StageCheckState::Unstaged => self.unstaged = self.unstaged.saturating_add(1),
            StageCheckState::FullyStaged => {
                self.fully_staged = self.fully_staged.saturating_add(1);
            }
            StageCheckState::PartiallyStaged => {
                self.partially_staged = self.partially_staged.saturating_add(1);
            }
            StageCheckState::Conflict => self.conflicts = self.conflicts.saturating_add(1),
        }
        self.state = if self.conflicts > 0 {
            StageCheckStateDefault::Conflict
        } else if self.fully_staged == self.total {
            StageCheckStateDefault::FullyStaged
        } else if self.unstaged == self.total {
            StageCheckStateDefault::Unstaged
        } else {
            StageCheckStateDefault::PartiallyStaged
        };
    }
}

/// Derives the exact `StageCheckState` from one parsed porcelain v2 status entry.
#[must_use]
pub const fn status_entry_stage_state(entry: &GitStatusEntry) -> StageCheckState {
    match entry {
        GitStatusEntry::Unmerged(_) => StageCheckState::Conflict,
        GitStatusEntry::Untracked(_) | GitStatusEntry::Ignored(_) => StageCheckState::Unstaged,
        GitStatusEntry::Changed(change) => {
            let x = change.code().index();
            let y = change.code().worktree();
            if x != '.' && y == '.' {
                StageCheckState::FullyStaged
            } else if x != '.' && y != '.' {
                StageCheckState::PartiallyStaged
            } else {
                StageCheckState::Unstaged
            }
        }
    }
}

/// Builds typed commit-tree entries from a live porcelain v2 status snapshot (excluding ignored).
#[must_use]
pub fn build_change_entries(entries: &[GitStatusEntry]) -> Vec<ChangeTreeEntry> {
    let mut out = Vec::new();
    for entry in entries {
        if matches!(entry, GitStatusEntry::Ignored(_)) {
            continue;
        }
        let path = String::from_utf8_lossy(entry.path_bytes()).replace('\\', "/");
        let stage_state = status_entry_stage_state(entry);
        let (badge, is_untracked, is_deleted, is_added) = match entry {
            GitStatusEntry::Unmerged(_) => ("!", false, false, false),
            GitStatusEntry::Untracked(_) => ("?", true, false, true),
            GitStatusEntry::Changed(change) => {
                let x = change.code().index();
                let y = change.code().worktree();
                let badge = if x == 'R' || y == 'R' {
                    "R"
                } else if x == 'C' || y == 'C' {
                    "C"
                } else if x == 'D' || y == 'D' {
                    "D"
                } else if x == 'A' || y == 'A' {
                    "A"
                } else {
                    "M"
                };
                (badge, false, x == 'D' || y == 'D', x == 'A' || y == 'A')
            }
            GitStatusEntry::Ignored(_) => continue,
        };
        out.push(ChangeTreeEntry {
            path,
            badge,
            stage_state,
            is_untracked,
            is_deleted,
            is_added,
        });
    }
    out.sort_by(|left, right| left.path.cmp(&right.path));
    out
}

/// Aggregates tri-state summaries for every ancestor folder (plus `""` for root) across all entries.
#[must_use]
pub fn aggregate_folder_states(
    entries: &[ChangeTreeEntry],
) -> BTreeMap<String, FolderStateSummary> {
    let mut map: BTreeMap<String, FolderStateSummary> = BTreeMap::new();
    for entry in entries {
        map.entry(String::new())
            .or_default()
            .record(entry.stage_state);
        let mut remainder = entry.path.as_str();
        while let Some((dir, _)) = remainder.rsplit_once('/') {
            map.entry(dir.to_owned())
                .or_default()
                .record(entry.stage_state);
            remainder = dir;
        }
    }
    map
}

/// Computes the combined tri-state for an arbitrary slice of child states.
#[must_use]
pub fn aggregate_states(states: impl IntoIterator<Item = StageCheckState>) -> StageCheckState {
    let mut summary = FolderStateSummary::default();
    for state in states {
        summary.record(state);
    }
    summary.state()
}

/// Stages whole literal worktree paths via `git add --` with `GIT_LITERAL_PATHSPECS=1`.
pub fn stage_whole_files<P: AsRef<Path>>(repo: &GitCliRepo, paths: &[P]) -> Result<(), GitError> {
    repo.stage_paths(paths)
}

/// Unstages whole literal paths via `git reset -q --` with `GIT_LITERAL_PATHSPECS=1`.
pub fn unstage_whole_files<P: AsRef<Path>>(repo: &GitCliRepo, paths: &[P]) -> Result<(), GitError> {
    repo.unstage_paths(paths)
}

/// Stages all non-conflict descendant files beneath `folder` (`""` matches all files).
pub fn stage_folder(
    repo: &GitCliRepo,
    folder: &str,
    entries: &[ChangeTreeEntry],
) -> Result<usize, GitError> {
    let prefix = normalized_folder_prefix(folder);
    let paths: Vec<&str> = entries
        .iter()
        .filter(|entry| {
            matches_folder(&entry.path, &prefix)
                && entry.stage_state != StageCheckState::Conflict
                && entry.stage_state != StageCheckState::FullyStaged
        })
        .map(ChangeTreeEntry::path)
        .collect();
    let count = paths.len();
    stage_whole_files(repo, &paths)?;
    Ok(count)
}

/// Unstages all non-conflict staged descendant files beneath `folder` (`""` matches all files).
pub fn unstage_folder(
    repo: &GitCliRepo,
    folder: &str,
    entries: &[ChangeTreeEntry],
) -> Result<usize, GitError> {
    let prefix = normalized_folder_prefix(folder);
    let paths: Vec<&str> = entries
        .iter()
        .filter(|entry| {
            matches_folder(&entry.path, &prefix)
                && entry.stage_state != StageCheckState::Conflict
                && entry.has_staged_changes()
        })
        .map(ChangeTreeEntry::path)
        .collect();
    let count = paths.len();
    unstage_whole_files(repo, &paths)?;
    Ok(count)
}

/// Normalizes a folder key so root is `""` and non-root folders end without a trailing slash.
fn normalized_folder_prefix(folder: &str) -> String {
    let trimmed = folder.trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}/")
    }
}

/// Reports whether a relative forward-slash file path belongs to the normalized folder prefix.
fn matches_folder(path: &str, prefix: &str) -> bool {
    prefix.is_empty() || path.starts_with(prefix)
}
