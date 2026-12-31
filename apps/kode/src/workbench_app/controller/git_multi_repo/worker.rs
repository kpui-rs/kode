// @author kongweiguang
#![deny(unsafe_code)]

//! Background worker fan-out, active-repo switching, and polling for multi-repository workspaces.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;

use kode_git::{
    DiscoveredRepo, GitCliRepo, RepoId, SharedGitService, aggregate_folder_states,
    build_change_entries, init_repository, list_branches, repo_owning_path,
};

use super::{MultiRepoSummaryBatch, OpenedRepoPayload, RepoSummaryItem};
use crate::workbench_app::controller::KodeWorkbench;

/// Bounded capacity for multi-repo background result channels.
const MULTI_REPO_CHANNEL_CAP: usize = 64;

impl KodeWorkbench {
    /// Installs discovered repositories after startup or manual re-scan and kicks off async summaries.
    pub(crate) fn apply_discovered_repos(
        &mut self,
        repos: Vec<DiscoveredRepo>,
        preferred_index: Option<usize>,
        active_repo: Option<GitCliRepo>,
        active_service: Option<Arc<SharedGitService>>,
    ) {
        self.git_multi.scanning = false;
        self.git_multi.repos = repos;
        self.git_multi.active_index = if self.git_multi.repos.is_empty() {
            None
        } else {
            preferred_index
                .filter(|&i| i < self.git_multi.repos.len())
                .or(Some(0))
        };
        self.git_multi.log_filter_repo_index = self.git_multi.active_index;
        for repo in &self.git_multi.repos {
            if let Some(hint) = repo.branch_hint.as_ref() {
                self.git_multi
                    .cached_branch_names
                    .entry(repo.dirs.worktree_root.clone())
                    .or_insert_with(|| hint.clone());
            }
        }
        self.git_service = active_service.clone();
        self.git
            .set_repo_and_service(active_repo, active_service.clone());
        // Skip syncing the cleared pre-snapshot GitPanel placeholder into cached_entries.
        self.git_multi.last_synced_git_gen = self.git.git_gen();
        if let Some(active) = self
            .git_multi
            .active_index
            .and_then(|i| self.git_multi.repos.get(i))
        {
            self.git_log
                .retarget_repo_async(active.dirs.worktree_root.clone(), active_service);
            if let Some(hint) = active.branch_hint.as_deref() {
                self.git.set_branch_hint_if_empty(hint);
            }
        } else {
            self.git_log.clear_repo_none();
        }
        if self.git.has_repo() {
            self.request_git_async_refresh();
        }
        if self.git_multi.repos.len() > 1 {
            self.spawn_multi_repo_summaries();
        }
        self.git_multi.mark_dirty();
    }

    /// Switches the active repository asynchronously with ZERO UI-thread Git subprocesses.
    pub(crate) fn switch_active_git_repo(&mut self, index: usize) -> bool {
        let Some(target) = self.git_multi.repos.get(index).cloned() else {
            return false;
        };
        if self.git_multi.active_index == Some(index) && (self.git.has_repo() || self.git_multi.open_rx.is_some()) {
            return false;
        }
        self.git_multi.active_index = Some(index);
        self.git_multi.log_filter_repo_index = Some(index);
        let dirs = target.dirs.clone();
        let root = dirs.worktree_root.clone();
        // Read `.git/HEAD` directly (zero subprocesses) so branch changes made externally or
        // after startup are reflected immediately on the Topbar pill when switching repos.
        let fresh_branch = kode_git::read_head_branch_fast(&dirs.git_dir);
        let branch_label = fresh_branch
            .clone()
            .or_else(|| self.git_multi.cached_branch_names.get(&root).cloned())
            .or_else(|| target.branch_hint.clone());
        if let Some(branch) = fresh_branch {
            self.git_multi
                .cached_branch_names
                .insert(root.clone(), branch.clone());
            if let Some(entry) = self.git_multi.repos.get_mut(index) {
                entry.branch_hint = Some(branch);
            }
        }
        let service = Arc::new(SharedGitService::new(
            RepoId::new((index as u64).saturating_add(1)),
            dirs,
        ));
        self.git.cancel_in_flight();
        self.git_service = Some(service.clone());
        self.git.set_repo_root_and_service(
            root.clone(),
            None,
            Some(service.clone()),
            branch_label.as_deref(),
        );
        // Prevent the empty post-switch placeholder from clobbering cached multi-repo rows
        // once `open_rx` completes and before the fresh async status snapshot lands.
        self.git_multi.last_synced_git_gen = self.git.git_gen();
        self.git_log.retarget_repo_async(root.clone(), Some(service.clone()));
        self.spawn_repo_open_async(root, service);
        self.git_multi.mark_dirty();
        true
    }

    /// Opens `GitCliRepo` strictly on a background worker thread (5 `git.exe` calls off UI thread).
    fn spawn_repo_open_async(&mut self, root: PathBuf, service: Arc<SharedGitService>) {
        self.git_multi.open_gen = self.git_multi.open_gen.wrapping_add(1);
        let generation = self.git_multi.open_gen;
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::sync_channel(MULTI_REPO_CHANNEL_CAP);
        self.git_multi.open_rx = Some(rx);
        let spawn = std::thread::Builder::new()
            .name("kode-git-open".to_owned())
            .spawn(move || {
                let opened = GitCliRepo::open(&root).ok();
                let _ = tx.try_send(OpenedRepoPayload {
                    generation,
                    root,
                    repo: opened,
                    service,
                });
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
        if spawn.is_err() {
            self.git_multi.open_rx = None;
        }
    }

    /// Targets bottom Git Log to a specific discovered repo without changing active commit repo.
    pub(crate) fn select_git_log_repo(&mut self, index: Option<usize>) -> bool {
        let target_idx = index.or(self.git_multi.active_index).unwrap_or(0);
        let Some(target) = self.git_multi.repos.get(target_idx).cloned() else {
            return false;
        };
        self.git_multi.log_filter_repo_index = Some(target_idx);
        let service = Arc::new(SharedGitService::new(
            RepoId::new((target_idx as u64).saturating_add(1)),
            target.dirs.clone(),
        ));
        self.git_log
            .retarget_repo_async(target.dirs.worktree_root, Some(service));
        self.git_multi.mark_dirty();
        true
    }

    /// Auto-follows the repository owning the active editor document on tab activation.
    ///
    /// Returns immediately in single-repo workspaces without cloning paths or touching Git state.
    pub(crate) fn follow_active_document_repo(&mut self) -> bool {
        if self.git_multi.repos.len() <= 1 || self.git.is_committing() {
            return false;
        }
        let Some(abs_path) = self
            .registry
            .active_document()
            .and_then(|tab| tab.buffer().metadata().path().map(Path::to_path_buf))
        else {
            return false;
        };
        self.follow_repo_for_path(&abs_path)
    }

    /// Auto-follows the repository owning `path` when switching or opening tabs.
    pub(crate) fn follow_repo_for_path(&mut self, path: &Path) -> bool {
        if self.git_multi.repos.len() <= 1 || self.git.is_committing() {
            return false;
        }
        let Some(owner) = repo_owning_path(&self.git_multi.repos, path) else {
            return false;
        };
        let target_root = owner.dirs.worktree_root.clone();
        if let Some(idx) = self
            .git_multi
            .repos
            .iter()
            .position(|r| r.dirs.worktree_root == target_root)
            && self.git_multi.active_index != Some(idx)
        {
            return self.switch_active_git_repo(idx);
        }
        false
    }

    /// Initializes a new Git repository in `self.root` asynchronously for the empty-state CTA.
    pub(crate) fn begin_init_workspace_repo(&mut self) {
        if self.git_multi.initializing {
            return;
        }
        self.git_multi.initializing = true;
        self.git_multi.mark_dirty();
        let root = self.root.clone();
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::sync_channel(MULTI_REPO_CHANNEL_CAP);
        self.git_multi.init_rx = Some(rx);
        let spawn = std::thread::Builder::new()
            .name("kode-git-init".to_owned())
            .spawn(move || {
                let res = init_repository(&root)
                    .map(|dirs| {
                        let opened = GitCliRepo::open(&dirs.worktree_root).ok();
                        (dirs, opened)
                    })
                    .map_err(|e| e.to_string());
                let _ = tx.try_send(res);
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
        if spawn.is_err() {
            self.git_multi.initializing = false;
            self.git_multi.init_rx = None;
            self.git_multi.mark_dirty();
        }
    }

    /// Spawns a single background thread reading status & branch names across every discovered repo.
    pub(crate) fn spawn_multi_repo_summaries(&mut self) {
        if self.git_multi.repos.is_empty() {
            return;
        }
        self.git_multi.summary_gen = self.git_multi.summary_gen.saturating_add(1);
        let generation = self.git_multi.summary_gen;
        let roots: Vec<PathBuf> = self
            .git_multi
            .repos
            .iter()
            .map(|r| r.dirs.worktree_root.clone())
            .collect();
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::sync_channel(MULTI_REPO_CHANNEL_CAP);
        self.git_multi.summary_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("kode-git-multi-sum".to_owned())
            .spawn(move || {
                let mut items = Vec::with_capacity(roots.len());
                for root in roots {
                    let Ok(repo) = GitCliRepo::open(&root) else {
                        continue;
                    };
                    let entries = repo
                        .status()
                        .ok()
                        .map(|snapshot| build_change_entries(snapshot.entries()));
                    let (branch, branches) = match list_branches(&repo) {
                        Ok(list) => {
                            let current = list
                                .current_branch()
                                .map(str::to_owned)
                                .or_else(|| list.detached_head_oid().map(|_| "detached".to_owned()))
                                .unwrap_or_default();
                            let local_names: Vec<String> = list
                                .local()
                                .iter()
                                .map(|b| b.name().to_owned())
                                .collect();
                            (current, local_names)
                        }
                        Err(_) => (String::new(), Vec::new()),
                    };
                    items.push(RepoSummaryItem {
                        worktree_root: root,
                        branch,
                        branches,
                        entries,
                    });
                }
                let _ = tx.try_send(MultiRepoSummaryBatch { generation, items });
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
    }

    /// Non-blockingly drains completed multi-repo status summaries, async opens, and `git init`.
    pub(crate) fn poll_git_multi_repo(&mut self) -> bool {
        let mut changed = self.poll_opened_repo();
        changed |= self.poll_summary_batch();
        changed |= self.poll_init_repo();
        changed
    }

    fn poll_opened_repo(&mut self) -> bool {
        let Some(rx) = self.git_multi.open_rx.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(payload)
                if payload.generation == self.git_multi.open_gen
                    && self
                        .git_multi
                        .active_index
                        .and_then(|i| self.git_multi.repos.get(i))
                        .is_some_and(|r| r.dirs.worktree_root == payload.root) =>
            {
                self.git.set_repo_and_service(payload.repo, Some(payload.service));
                // Keep cached_entries intact until the newly spawned async snapshot commits.
                self.git_multi.last_synced_git_gen = self.git.git_gen();
                if self.git.has_repo() {
                    self.request_git_async_refresh();
                }
                self.git_multi.mark_dirty();
                true
            }
            Ok(_) | Err(mpsc::TryRecvError::Disconnected) => false,
            Err(mpsc::TryRecvError::Empty) => {
                self.git_multi.open_rx = Some(rx);
                false
            }
        }
    }

    fn poll_summary_batch(&mut self) -> bool {
        let Some(rx) = self.git_multi.summary_rx.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(batch) if batch.generation == self.git_multi.summary_gen => {
                for item in batch.items {
                    if !item.branch.is_empty() {
                        self.git_multi
                            .cached_branch_names
                            .insert(item.worktree_root.clone(), item.branch);
                    }
                    self.git_multi
                        .cached_branches
                        .insert(item.worktree_root.clone(), item.branches);
                    if let Some(entries) = item.entries {
                        let folders = Arc::new(aggregate_folder_states(&entries));
                        self.git_multi
                            .cached_folders
                            .insert(item.worktree_root.clone(), folders);
                        self.git_multi
                            .cached_entries
                            .insert(item.worktree_root, Arc::from(entries));
                    }
                }
                self.git_multi.status_rev = self.git_multi.status_rev.wrapping_add(1);
                self.git_multi.mark_dirty();
                true
            }
            Ok(_) | Err(mpsc::TryRecvError::Disconnected) => false,
            Err(mpsc::TryRecvError::Empty) => {
                self.git_multi.summary_rx = Some(rx);
                false
            }
        }
    }

    fn poll_init_repo(&mut self) -> bool {
        let Some(rx) = self.git_multi.init_rx.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok((dirs, repo))) => {
                self.git_multi.initializing = false;
                let name = dirs
                    .worktree_root
                    .file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .unwrap_or("repo")
                    .to_owned();
                let branch_hint = kode_git::read_head_branch_fast(&dirs.git_dir);
                let service = Arc::new(SharedGitService::new(RepoId::new(1), dirs.clone()));
                let discovered = DiscoveredRepo {
                    dirs,
                    name,
                    relative_path: String::from("."),
                    branch_hint,
                };
                self.apply_discovered_repos(vec![discovered], Some(0), repo, Some(service));
                true
            }
            Ok(Err(err)) => {
                self.git_multi.initializing = false;
                self.push_service_error(format!("Git init failed: {err}"));
                self.git_multi.mark_dirty();
                true
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.git_multi.init_rx = Some(rx);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.git_multi.initializing = false;
                self.git_multi.mark_dirty();
                true
            }
        }
    }

    /// Returns discovered workspace repositories in stable order.
    #[must_use]
    pub(crate) fn discovered_repos(&self) -> &[DiscoveredRepo] {
        &self.git_multi.repos
    }

    /// Pre-populates discovered workspace repositories inside multi-repo unit tests.
    #[cfg(test)]
    pub(crate) fn set_discovered_repos_for_test(
        &mut self,
        repos: Vec<DiscoveredRepo>,
        active_index: Option<usize>,
    ) {
        self.git_multi.repos = repos;
        self.git_multi.active_index = active_index;
    }

    /// Projects the current multi-repo UI snapshot preserving expand/collapse flags.
    #[cfg(test)]
    pub(crate) fn git_multi_ui_snapshot(
        &self,
        previous: &super::GitMultiRepoUi,
    ) -> super::GitMultiRepoUi {
        self.git_multi.to_ui_preserving(previous)
    }

    /// Returns the number of discovered repositories in the current workspace.
    #[cfg(test)]
    pub(crate) fn discovered_repo_count(&self) -> usize {
        self.git_multi.repos.len()
    }

    /// Returns the active repository index when one is selected.
    #[cfg(test)]
    pub(crate) const fn active_repo_index(&self) -> Option<usize> {
        self.git_multi.active_index
    }

    /// Returns the revision counter bumped whenever multi-repo status summaries update.
    #[cfg(test)]
    pub(crate) const fn git_multi_status_rev(&self) -> u64 {
        self.git_multi.status_rev
    }

    /// Returns the cached tri-state stage status for `rel_path` in `root` with zero Git I/O.
    #[must_use]
    pub(crate) fn cached_stage_state_in_repo(
        &self,
        root: &Path,
        rel_path: &str,
    ) -> Option<kode_git::StageCheckState> {
        self.git_multi.cached_stage_state(root, rel_path)
    }

    /// Returns the active repository's worktree root, falling back to workspace root.
    pub(crate) fn active_git_repo_root(&self) -> PathBuf {
        self.git_multi
            .active_index
            .and_then(|i| self.git_multi.repos.get(i))
            .map(|r| r.dirs.worktree_root.clone())
            .or_else(|| self.git.repo().map(|r| r.worktree_dir().to_path_buf()))
            .unwrap_or_else(|| self.root.clone())
    }
}
