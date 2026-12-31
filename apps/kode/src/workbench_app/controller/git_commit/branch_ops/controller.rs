// @author kongweiguang

//! Controller entry points starting tracked background branch operations.

use kode_git::commit_flow::validate_branch_name;

use super::super::super::KodeWorkbench;
use super::types::{BranchOpRequest, BranchRetry, PushConfirmRequest};
use crate::workbench_app::i18n::tr;

impl KodeWorkbench {
    /// Returns the active sub-repository worktree root, falling back to `git.repo()` or workspace root.
    ///
    /// Preferring `git_multi.active_index` guarantees every branch popup operation targets the
    /// currently selected sub-repository even if a prior `GitCliRepo` handle is still switching out
    /// asynchronously.
    pub(crate) fn active_branch_repo_root(&self) -> std::path::PathBuf {
        if let Some(idx) = self.git_multi.active_index
            && let Some(entry) = self.git_multi.repos.get(idx)
        {
            return entry.dirs.worktree_root.clone();
        }
        if let Some(repo) = self.git.repo() {
            return repo.worktree_dir().to_path_buf();
        }
        std::path::PathBuf::from(self.workspace_root_str())
    }

    /// Selects the discovered sub-repository owning the currently active editor tab.
    ///
    /// Longest-prefix matching handles nested sub-repositories deterministically without
    /// overriding explicit user switches made after the popup is already open.
    pub(crate) fn sync_active_repo_to_active_editor(&mut self) -> bool {
        if self.git_multi.repos.len() < 2 {
            return false;
        }
        let Some(doc) = self.registry.active_document() else {
            return false;
        };
        let raw_path = doc.display_path().trim();
        if raw_path.is_empty() {
            return false;
        }
        let doc_path = std::path::Path::new(raw_path);
        let full_path = if doc_path.is_absolute() {
            doc_path.to_path_buf()
        } else {
            std::path::Path::new(&self.workspace_root_str()).join(doc_path)
        };
        let Some(idx) = self.repo_index_for_path(&full_path) else {
            return false;
        };
        if self.git_multi.active_index == Some(idx) {
            return false;
        }
        self.switch_active_git_repo(idx)
    }

    /// Returns the index of the discovered repository whose worktree root best matches `path`.
    fn repo_index_for_path(&self, path: &std::path::Path) -> Option<usize> {
        let doc_canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let doc_norm = normalize_path_for_prefix(&doc_canon);
        let mut best: Option<(usize, usize)> = None;
        for (idx, repo) in self.git_multi.repos.iter().enumerate() {
            let root_canon = std::fs::canonicalize(&repo.dirs.worktree_root)
                .unwrap_or_else(|_| repo.dirs.worktree_root.clone());
            let root_norm = normalize_path_for_prefix(&root_canon);
            if doc_norm == root_norm
                || doc_norm
                    .strip_prefix(&root_norm)
                    .is_some_and(|rest| rest.starts_with('/'))
            {
                let len = root_norm.len();
                if best.is_none_or(|(_, best_len)| len > best_len) {
                    best = Some((idx, len));
                }
            }
        }
        best.map(|(idx, _)| idx)
    }

    /// Returns the active branch inventory snapshot for keyboard navigation.
    pub(crate) fn branch_inventory(&self) -> &kode_git::BranchList {
        self.git.branches()
    }

    /// Returns the active branch short label for keyboard navigation.
    pub(crate) fn active_branch_label(&self) -> &str {
        self.git.branch()
    }

    /// Populates the active repository's local branches immediately when opening the Branch Popup.
    ///
    /// After `sync_active_repo_to_active_editor()` switches sub-repositories, `switch_active_git_repo`
    /// clears `git.repo` and `git.branches` while opening the new repo asynchronously. Hydrating on
    /// popup open avoids rendering "No branches found" until the user manually clicks Fetch.
    pub(crate) fn hydrate_branch_inventory_on_popup_open(&mut self) {
        let needs_sync_open = self.git.repo().is_none() && self.git_multi.active_index.is_some();
        let needs_branches = self.git.branches().local().is_empty();
        if needs_sync_open {
            let root = self.active_branch_repo_root();
            if let Ok(repo) = kode_git::GitCliRepo::open(&root) {
                self.git
                    .set_repo_and_service(Some(repo), self.git_service.clone());
                self.git.refresh_commit_metadata();
                self.ensure_branch_inventory_loaded();
                return;
            }
        } else if needs_branches && self.git.repo().is_some() {
            self.git.refresh_commit_metadata();
        }
        self.ensure_branch_inventory_loaded();
    }

    #[cfg(test)]
    pub(crate) fn set_multi_repo_for_branch_test(
        &mut self,
        repos: Vec<kode_git::DiscoveredRepo>,
        active_index: Option<usize>,
    ) {
        self.git_multi.repos = repos;
        self.git_multi.active_index = active_index;
        self.git.set_repo_and_service(None, None);
    }

    #[cfg(test)]
    pub(crate) fn set_multi_repo_active_keeping_stale_repo_for_test(
        &mut self,
        repos: Vec<kode_git::DiscoveredRepo>,
        active_index: Option<usize>,
    ) {
        self.git_multi.repos = repos;
        self.git_multi.active_index = active_index;
    }

    /// Returns the active repository worktree root for branch operations.
    fn branch_repo_root(&self) -> Result<std::path::PathBuf, String> {
        if let Some(idx) = self.git_multi.active_index
            && let Some(entry) = self.git_multi.repos.get(idx)
        {
            return Ok(entry.dirs.worktree_root.clone());
        }
        if let Some(repo) = self.git.repo() {
            return Ok(repo.worktree_dir().to_path_buf());
        }
        Err(tr("git-repo-unavailable"))
    }

    /// Collects relative paths of open kode buffers with unsaved edits.
    pub(crate) fn dirty_open_buffer_paths(&self) -> Vec<String> {
        self.registry
            .documents()
            .filter(|entry| entry.buffer().is_dirty())
            .map(|entry| entry.display_path().replace('\\', "/"))
            .map(|path| path.trim().to_owned())
            .filter(|path| !path.is_empty())
            .collect()
    }

    /// Starts a tracked non-blocking checkout preflight/checkout operation.
    pub(crate) fn begin_checkout_flow(&mut self, target: &str) -> Result<(), String> {
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let root = self.branch_repo_root()?;
        let dirty_open = self.dirty_open_buffer_paths();
        self.git_log
            .start_branch_request(
                root,
                BranchOpRequest::Checkout {
                    target: target.to_owned(),
                    dirty_open,
                },
            )
            .map(|_| ())
    }

    /// Saves dirty kode buffers and starts a verified stash-and-switch transaction.
    pub(crate) fn begin_stash_switch_flow(
        &mut self,
        target: &str,
        stash_message: &str,
    ) -> Result<(), String> {
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let root = self.branch_repo_root()?;
        self.save_dirty_file_backed_documents()?;
        self.git_log
            .start_branch_request(
                root,
                BranchOpRequest::StashSwitch {
                    target: target.to_owned(),
                    stash_message: stash_message.to_owned(),
                },
            )
            .map(|_| ())
    }

    /// Validates and starts background branch creation anchored to `repo_root` when provided.
    pub(crate) fn begin_create_branch_flow_in_repo(
        &mut self,
        repo_root: Option<std::path::PathBuf>,
        name: &str,
        start_point: Option<&str>,
        checkout: bool,
    ) -> Result<(), String> {
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let trimmed = name.trim();
        validate_branch_name(trimmed).map_err(|issue| issue.detail().to_owned())?;
        let root = match repo_root.filter(|p| !p.as_os_str().is_empty()) {
            Some(path) => path,
            None => self.branch_repo_root()?,
        };
        self.git_log
            .start_branch_request(
                root,
                BranchOpRequest::Create {
                    name: trimmed.to_owned(),
                    start_point: start_point.map(str::to_owned),
                    checkout,
                },
            )
            .map(|_| ())
    }

    /// Starts a tracked fast-forward-only update operation.
    pub(crate) fn begin_update_flow(&mut self) -> Result<(), String> {
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let root = self.branch_repo_root()?;
        self.git_log
            .start_branch_request(root, BranchOpRequest::Update)
            .map(|_| ())
    }

    /// Starts a tracked `git fetch --prune` operation against the active sub-repository.
    pub(crate) fn begin_fetch_flow(&mut self) -> Result<(), String> {
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let root = self.branch_repo_root()?;
        self.git_log
            .start_branch_request(root, BranchOpRequest::Fetch)
            .map(|_| ())
    }

    /// Starts a tracked background push-preview build without contacting the network.
    pub(crate) fn begin_push_preview_flow(&mut self) -> Result<(), String> {
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let root = self.branch_repo_root()?;
        self.git_log
            .start_branch_request(root, BranchOpRequest::PushPreview)
            .map(|_| ())
    }

    /// Starts a tracked exact-OID push confirmation after preview review.
    pub(crate) fn begin_push_confirm_flow(
        &mut self,
        confirm: PushConfirmRequest,
    ) -> Result<(), String> {
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let root = self.branch_repo_root()?;
        self.git_log
            .start_branch_request(root, BranchOpRequest::PushConfirm(confirm))
            .map(|_| ())
    }

    /// Re-runs the last failed branch operation using fresh dirty-buffer state.
    pub(crate) fn begin_branch_retry_flow(&mut self, retry: &BranchRetry) -> Result<(), String> {
        if let BranchRetry::StashSwitch {
            target,
            stash_message,
        } = retry
        {
            return self.begin_stash_switch_flow(target, stash_message);
        }
        if self.git_log.active_branch_op_snapshot().is_some() {
            return Err(tr("git-op-running-bg"));
        }
        let root = self.branch_repo_root()?;
        let dirty_open = self.dirty_open_buffer_paths();
        let request = retry.to_request(dirty_open);
        self.git_log.start_branch_request(root, request).map(|_| ())
    }

    /// Requests cooperative cancellation of the active safe stage.
    pub(crate) fn cancel_branch_operation(&mut self) -> bool {
        self.git_log.cancel_active_branch_op()
    }

    /// Completes the passive list refresh once the background snapshot worker is idle.
    pub(crate) fn poll_branch_list_refresh(&mut self) -> bool {
        let updating = self.git.is_updating();
        let count = self.git.branches().local().len() + self.git.branches().remote().len();
        self.git_log
            .complete_branch_list_refresh_if_idle(updating, count)
    }

    /// Notes that a branch operation moved HEAD to a known branch label and updates topbar state immediately.
    pub(crate) fn note_branch_transition(&mut self, label: &str) {
        self.git_log.note_branch_transition(label);
        self.git.set_active_branch_label(label);
        let _ = self.sync_active_repo_multi_cache();
    }

    /// Reads `.git/HEAD` without spawning a subprocess so the topbar branch chip refreshes immediately.
    pub(crate) fn sync_branch_label_from_head(&mut self) {
        let Some(repo) = self.git.repo() else {
            return;
        };
        let label = kode_git::read_head_branch_fast(repo.git_dir())
            .unwrap_or_else(|| "detached".to_owned());
        self.note_branch_transition(&label);
    }

    /// Describes in-flight branch operations for close-negotiation reporting.
    pub(crate) fn in_flight_branch_op_blockers(&self) -> Vec<String> {
        self.git_log
            .active_branch_op_summary()
            .into_iter()
            .collect()
    }
}

/// Normalizes a filesystem path to forward slashes for deterministic prefix comparisons.
fn normalize_path_for_prefix(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let stripped = raw.strip_prefix("//?/").unwrap_or(&raw);
    let trimmed = stripped.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed.to_owned()
    }
}
