// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-repository discovery, active-repo routing, and background status/branch fan-out.
//!
//! Keeps discovered repositories authoritative inside `KodeWorkbench` while mirroring a compact,
//! immutable `GitMultiRepoUi` snapshot into `Wave6ShellState` so Topbar, Branch Popup, Commit,
//! and bottom Git Log emitters render multi-repo controls with zero UI-thread Git I/O.

mod worker;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use kode_core::workspace::GitFileStatus;
use kode_git::{ChangeTreeEntry, DiscoveredRepo, FolderStateSummary, StageCheckState};

use crate::workbench_app::messages::WorkbenchState;

/// Compact per-repository UI projection mirrored into `Wave6ShellState`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GitRepoUiEntry {
    pub(crate) index: usize,
    pub(crate) name: String,
    pub(crate) relative_path: String,
    pub(crate) branch: String,
    pub(crate) color_slot: u8,
    pub(crate) is_active: bool,
    pub(crate) expanded: bool,
    pub(crate) branches: Vec<String>,
    pub(crate) change_count: usize,
}

/// Compact per-repository dirty/untracked file bucket for the Commit panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RepoCommitGroupUi {
    pub(crate) repo_index: usize,
    pub(crate) repo_name: String,
    pub(crate) relative_path: String,
    pub(crate) branch: String,
    pub(crate) color_slot: u8,
    pub(crate) entries: Arc<[ChangeTreeEntry]>,
}

/// Immutable multi-repo presentation snapshot consumed by Topbar, Branch Popup, Commit, and Log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GitMultiRepoUi {
    pub(crate) scanning: bool,
    pub(crate) initializing: bool,
    pub(crate) repos: Vec<GitRepoUiEntry>,
    pub(crate) active_index: Option<usize>,
    /// `None` means active repository; `Some(i)` filters Git Log to repository `i`.
    pub(crate) log_filter_repo_index: Option<usize>,
    pub(crate) expanded_repos: BTreeSet<usize>,
    pub(crate) collapsed_commit_repos: BTreeSet<usize>,
    pub(crate) commit_groups: Vec<RepoCommitGroupUi>,
    pub(crate) common_local_branches: Vec<String>,
}

impl GitMultiRepoUi {
    /// Returns whether the workspace contains two or more Git repositories.
    #[must_use]
    pub(crate) fn is_multi_repo(&self) -> bool {
        self.repos.len() > 1
    }

    /// Returns the active repository entry when one is selected.
    #[must_use]
    pub(crate) fn active_repo(&self) -> Option<&GitRepoUiEntry> {
        let idx = self.active_index?;
        self.repos.get(idx)
    }

    /// Returns a human-readable tooltip summarizing all discovered repos and branches.
    #[must_use]
    pub(crate) fn multi_repo_tooltip(&self) -> String {
        self.repos
            .iter()
            .map(|r| {
                let branch = if r.branch.is_empty() {
                    "detached"
                } else {
                    r.branch.as_str()
                };
                format!("{}: {}", r.name, branch)
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// Background multi-repo status + branch inventory result tagged with `generation`.
pub(super) struct MultiRepoSummaryBatch {
    pub(super) generation: u64,
    pub(super) items: Vec<RepoSummaryItem>,
}

pub(super) struct RepoSummaryItem {
    pub(super) worktree_root: PathBuf,
    pub(super) branch: String,
    pub(super) branches: Vec<String>,
    /// `None` preserves the last cached entries when a transient `git status` fails.
    pub(super) entries: Option<Vec<ChangeTreeEntry>>,
}

/// Result returned by the background `git init` + `GitCliRepo::open` worker thread.
pub(super) type InitRepoResult =
    Result<(kode_git::ResolvedGitDirs, Option<kode_git::GitCliRepo>), String>;

/// Completed background `GitCliRepo::open` result tagged with `(generation, root)`.
pub(super) struct OpenedRepoPayload {
    pub(super) generation: u64,
    pub(super) root: PathBuf,
    pub(super) repo: Option<kode_git::GitCliRepo>,
    pub(super) service: Arc<kode_git::SharedGitService>,
}

/// Authoritative controller-side multi-repo tracking and background fan-out state.
#[derive(Debug, Default)]
pub(crate) struct GitMultiRepoState {
    pub(crate) repos: Vec<DiscoveredRepo>,
    pub(crate) active_index: Option<usize>,
    pub(crate) log_filter_repo_index: Option<usize>,
    pub(crate) scanning: bool,
    pub(crate) initializing: bool,
    pub(super) summary_gen: u64,
    pub(super) open_gen: u64,
    pub(super) summary_rx: Option<Receiver<MultiRepoSummaryBatch>>,
    pub(super) open_rx: Option<Receiver<OpenedRepoPayload>>,
    pub(super) init_rx: Option<Receiver<InitRepoResult>>,
    pub(super) cached_branches: BTreeMap<PathBuf, Vec<String>>,
    pub(super) cached_branch_names: BTreeMap<PathBuf, String>,
    pub(super) cached_entries: BTreeMap<PathBuf, Arc<[ChangeTreeEntry]>>,
    pub(super) cached_folders: BTreeMap<PathBuf, Arc<BTreeMap<String, FolderStateSummary>>>,
    pub(super) status_rev: u64,
    pub(super) last_synced_git_gen: u64,
    pub(super) dirty_for_ui: bool,
}

/// Converts a `ChangeTreeEntry` into the shared workspace Git status color token.
#[must_use]
pub(crate) const fn entry_file_status(entry: &ChangeTreeEntry) -> GitFileStatus {
    if matches!(entry.stage_state(), StageCheckState::Conflict) {
        GitFileStatus::Conflict
    } else if entry.is_untracked() {
        GitFileStatus::Untracked
    } else if entry.is_deleted() {
        GitFileStatus::Deleted
    } else if entry.is_added() {
        GitFileStatus::Added
    } else {
        GitFileStatus::Modified
    }
}

/// Normalizes a repository-relative prefix to forward slashes without leading `./` or trailing `/`.
pub(crate) fn normalize_repo_prefix(relative_path: &str) -> String {
    let normalized = relative_path.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./").trim_matches('/');
    if trimmed == "." {
        String::new()
    } else {
        trimmed.to_owned()
    }
}

impl GitMultiRepoState {
    /// Returns the revision counter bumped whenever cached multi-repo Git statuses update.
    #[must_use]
    pub(crate) const fn status_rev(&self) -> u64 {
        self.status_rev
    }

    /// Aggregates workspace-relative Git statuses across every discovered sub-repository.
    ///
    /// Explorer displays workspace-relative paths while each repo stores repo-relative entries;
    /// prefixing every repo's cached entries ensures secondary sub-repos get accurate colors and
    /// badges alongside the active repository.
    #[must_use]
    pub(crate) fn aggregated_explorer_statuses(&self) -> BTreeMap<String, GitFileStatus> {
        let mut statuses = BTreeMap::new();
        for repo in &self.repos {
            let Some(entries) = self.cached_entries.get(&repo.dirs.worktree_root) else {
                continue;
            };
            let prefix = normalize_repo_prefix(&repo.relative_path);
            for entry in entries.iter() {
                let rel = entry.path().replace('\\', "/");
                let full = if prefix.is_empty() {
                    rel
                } else {
                    format!("{prefix}/{rel}")
                };
                statuses.insert(full, entry_file_status(entry));
            }
        }
        statuses
    }

    /// Resolves the normalized workspace-relative prefix of the active repository, if any.
    #[must_use]
    pub(crate) fn active_repo_prefix(&self) -> Option<String> {
        let idx = self.active_index?;
        let repo = self.repos.get(idx)?;
        Some(normalize_repo_prefix(&repo.relative_path))
    }

    /// Returns the cached tri-state stage status for `rel_path` inside `root` without Git I/O.
    #[must_use]
    pub(crate) fn cached_stage_state(
        &self,
        root: &std::path::Path,
        rel_path: &str,
    ) -> Option<StageCheckState> {
        let normalized = rel_path.replace('\\', "/");
        self.cached_entries
            .get(root)?
            .iter()
            .find(|entry| entry.path().replace('\\', "/") == normalized)
            .map(ChangeTreeEntry::stage_state)
    }
    /// Creates an initial state marking discovery in flight when `pending` is `true`.
    pub(crate) fn new(pending: bool) -> Self {
        Self {
            scanning: pending,
            ..Self::default()
        }
    }

    /// Computes a stable deterministic badge palette slot for project badges.
    pub(crate) fn color_slot_for(index: usize) -> u8 {
        ((index + 2) % 8) as u8
    }

    /// Keeps the active repository's cached commit-tree snapshot aligned with `GitPanel`.
    ///
    /// Multi-repo Commit groups read from `cached_entries`, while staging/unstaging updates
    /// `GitPanel` directly. Syncing here ensures checkboxes and status badges update on the
    /// same frame as `Commit (N)` without waiting for a full background multi-repo rescan.
    pub(crate) fn sync_active_entry_cache(
        &mut self,
        entries: Arc<[ChangeTreeEntry]>,
        folders: Arc<BTreeMap<String, FolderStateSummary>>,
        branch: &str,
        git_gen: u64,
    ) -> bool {
        let Some(root) = self
            .active_index
            .and_then(|i| self.repos.get(i))
            .map(|r| r.dirs.worktree_root.clone())
        else {
            return false;
        };
        let entries_changed = self
            .cached_entries
            .get(&root)
            .is_none_or(|prev| prev.as_ref() != entries.as_ref());
        let folders_changed = self
            .cached_folders
            .get(&root)
            .is_none_or(|prev| prev.as_ref() != folders.as_ref());
        let branch_changed = !branch.trim().is_empty()
            && self
                .cached_branch_names
                .get(&root)
                .is_none_or(|prev| prev != branch);
        self.last_synced_git_gen = git_gen;
        if !(entries_changed || folders_changed || branch_changed) {
            return false;
        }
        self.cached_entries.insert(root.clone(), entries);
        self.cached_folders.insert(root.clone(), folders);
        if branch_changed {
            self.cached_branch_names.insert(root, branch.to_owned());
        }
        self.status_rev = self.status_rev.wrapping_add(1);
        self.dirty_for_ui = true;
        true
    }

    pub(super) fn mark_dirty(&mut self) {
        self.dirty_for_ui = true;
    }

    /// Projects the compact UI snapshot, preserving existing UI-only expand/collapse sets.
    pub(crate) fn to_ui_preserving(&self, previous: &GitMultiRepoUi) -> GitMultiRepoUi {
        let mut repos = Vec::with_capacity(self.repos.len());
        let mut commit_groups = Vec::with_capacity(self.repos.len());
        for (index, repo) in self.repos.iter().enumerate() {
            let root = &repo.dirs.worktree_root;
            let branch = self
                .cached_branch_names
                .get(root)
                .cloned()
                .or_else(|| repo.branch_hint.clone())
                .unwrap_or_default();
            let branches = self.cached_branches.get(root).cloned().unwrap_or_default();
            let entries = self
                .cached_entries
                .get(root)
                .cloned()
                .unwrap_or_else(|| Arc::from(Vec::new()));
            let color_slot = Self::color_slot_for(index);
            repos.push(GitRepoUiEntry {
                index,
                name: repo.name.clone(),
                relative_path: repo.relative_path.clone(),
                branch: branch.clone(),
                color_slot,
                is_active: self.active_index == Some(index),
                expanded: previous.expanded_repos.contains(&index),
                branches,
                change_count: entries.len(),
            });
            commit_groups.push(RepoCommitGroupUi {
                repo_index: index,
                repo_name: repo.name.clone(),
                relative_path: repo.relative_path.clone(),
                branch,
                color_slot,
                entries,
            });
        }
        let common_local_branches = compute_common_branches(&repos);
        GitMultiRepoUi {
            scanning: self.scanning,
            initializing: self.initializing,
            repos,
            active_index: self.active_index,
            log_filter_repo_index: self.log_filter_repo_index,
            expanded_repos: previous.expanded_repos.clone(),
            collapsed_commit_repos: previous.collapsed_commit_repos.clone(),
            commit_groups,
            common_local_branches,
        }
    }
}

/// Computes local branch names present in EVERY discovered repository (for the Common section).
fn compute_common_branches(repos: &[GitRepoUiEntry]) -> Vec<String> {
    if repos.len() <= 1 {
        return Vec::new();
    }
    let Some(first) = repos.first() else {
        return Vec::new();
    };
    let mut common: BTreeSet<String> = first.branches.iter().cloned().collect();
    if common.is_empty() {
        return Vec::new();
    }
    for repo in repos.iter().skip(1) {
        if repo.branches.is_empty() {
            return Vec::new();
        }
        let set: BTreeSet<&str> = repo.branches.iter().map(String::as_str).collect();
        common.retain(|name| set.contains(name.as_str()));
    }
    common.into_iter().collect()
}

/// Mirrors `KodeWorkbench`'s authoritative multi-repo state into `Wave6ShellState`.
pub(crate) fn sync_git_multi_ui(state: &mut WorkbenchState) -> bool {
    let snapshot = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        let _ = controller.sync_active_repo_multi_cache();
        if !controller.git_multi.dirty_for_ui {
            return false;
        }
        controller.git_multi.dirty_for_ui = false;
        controller.git_multi.to_ui_preserving(&state.shell.w6.git_multi)
    };
    let changed = state.shell.w6.git_multi != snapshot;
    state.shell.w6.git_multi = snapshot;
    changed
}

/// Forces an immediate UI snapshot mirror after toggling expansion or collapse flags.
pub(crate) fn force_sync_git_multi_ui(state: &mut WorkbenchState) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.git_multi.dirty_for_ui = false;
        state.shell.w6.git_multi = controller.git_multi.to_ui_preserving(&state.shell.w6.git_multi);
    }
}

/// Dispatches multi-repo actions routed through `CommitE2Msg` without bloating `actions.rs`.
pub(crate) fn dispatch_multi_repo_action(
    state: &mut WorkbenchState,
    msg: crate::workbench_app::emit::project::commit::actions::CommitE2Msg,
    idx: usize,
) {
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    match msg {
        CommitE2Msg::SwitchGitRepo(_) => {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                let _ = c.switch_active_git_repo(idx);
            }
        }
        CommitE2Msg::ToggleBranchRepoExpand(_) => {
            let set = &mut state.shell.w6.git_multi.expanded_repos;
            if !set.remove(&idx) {
                set.insert(idx);
            }
        }
        CommitE2Msg::ToggleCommitRepoCollapse(_) => {
            let set = &mut state.shell.w6.git_multi.collapsed_commit_repos;
            if !set.remove(&idx) {
                set.insert(idx);
            }
        }
        CommitE2Msg::SelectGitLogRepo(_) => {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                let _ = c.select_git_log_repo(Some(idx));
            }
        }
        CommitE2Msg::InitWorkspaceRepo => {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                c.begin_init_workspace_repo();
            }
        }
        _ => return,
    }
    force_sync_git_multi_ui(state);
}

#[cfg(test)]
#[path = "git_multi_repo/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "git_multi_repo/topbar_sync_tests.rs"]
mod topbar_sync_tests;
