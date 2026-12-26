// @author kongweiguang

//! Stateful controller owning the 3-mode Diff viewer and 3-pane bottom Git Log panel.

mod async_git;
mod context_menu;
mod diff;
mod filters;
mod hunk_ops;
#[cfg(test)]
mod tests;
mod types;
mod virtual_row;
mod filter_and_actions;
mod lane_navigation;

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use kode_git::{
    CommitChangedFile, CommitDetails, CommitFileTreeNode, CommitHandle, DiffDocument,
    DiffViewLayout, GitCliRepo, GitConsoleLog, GitLogFilter, GitRefEntry, GraphPaginator, HunkId,
    INITIAL_LOG_BATCH, build_commit_file_tree, flatten_commit_files, load_commit_details,
    load_refs,
};

pub(crate) use self::context_menu::CommitMenuExecution;
use self::diff::DEFAULT_DIFF_VISIBLE_ROWS;
pub(crate) use self::diff::DIFF_HORIZONTAL_SCROLL_COLS;
pub(crate) use self::types::{DiffViewData, GitLogViewData};
use self::virtual_row::{
    VIRTUAL_UNCOMMITTED_HANDLE, build_virtual_file_tree, compute_graph_layouts,
};
use self::filter_and_actions::Wave9GitLogState;
use self::lane_navigation::WpE4State;
#[allow(unused_imports, reason = "Re-exported for UI placement toggle and debounce tests")]
pub(crate) use self::lane_navigation::LogPlacement;

const DEFAULT_PAGE_SIZE: usize = INITIAL_LOG_BATCH;

/// Owns live Git log pagination, ref tree, selected commit details, console ring, and diff doc.
#[derive(Debug)]
pub(crate) struct GitLogController {
    root: PathBuf,
    repo_name: String,
    repo: Option<GitCliRepo>,
    refs: Vec<GitRefEntry>,
    paginator: GraphPaginator,
    graph_scroll_offset: usize,
    details_scroll_offset: usize,
    selected_handle: Option<CommitHandle>,
    selected_details: Option<CommitDetails>,
    collapsed_dirs: BTreeSet<String>,
    tree_mode: bool,
    console: GitConsoleLog,
    service: Option<std::sync::Arc<kode_git::SharedGitService>>,
    diff_doc: Option<DiffDocument>,
    diff_layout: DiffViewLayout,
    diff_active_hunk: usize,
    diff_active_hunk_id: Option<HunkId>,
    diff_scroll_row: usize,
    diff_viewport: diff::DiffViewViewportState,
    diff_visible_rows: usize,
    diff_file_list: Vec<(String, Option<String>)>,
    diff_file_index: usize,
    diff_snapshot_seq: u64,
    ignore_whitespace: bool,
    last_error: Option<String>,
    w9: Wave9GitLogState,
    e4: WpE4State,
    async_git: async_git::AsyncGitState,
}

impl GitLogController {
    /// Single source of truth for diff content rows, half-panes, gutters, and fold bars.
    pub(crate) const DIFF_ROW_HEIGHT_PX: f64 = diff::DIFF_ROW_HEIGHT_PX;
    /// Single source of truth for the Side-by-Side revision header bar height.
    pub(crate) const DIFF_HEADER_HEIGHT_PX: f64 = diff::DIFF_HEADER_HEIGHT_PX;
    /// Maximum changed-file detail rows emitted inside one virtual viewport window.
    pub(crate) const MAX_VISIBLE_DETAIL_ROWS: usize = 48;

    /// Computes the measured visible diff row budget from viewport height, drawer mode, and layout.
    pub(crate) fn visible_diff_rows(
        viewport_height: f32,
        drawer: crate::workbench_app::shell_state::DrawerMode,
        layout: DiffViewLayout,
    ) -> usize {
        diff::visible_diff_rows(viewport_height, drawer, layout)
    }

    /// Computes the maximum legal top-row offset so the diff surface never scrolls into blank space.
    pub(crate) const fn max_diff_scroll_row(total_rows: usize, visible_rows: usize) -> usize {
        diff::max_diff_scroll_row(total_rows, visible_rows)
    }

    /// Returns the shared viewport page size used identically by projection, emit, and paging.
    pub(crate) const fn diff_page_size(layout: DiffViewLayout) -> usize {
        match layout {
            DiffViewLayout::SideBySide | DiffViewLayout::Unified => DEFAULT_DIFF_VISIBLE_ROWS,
            DiffViewLayout::TopBottom => DEFAULT_DIFF_VISIBLE_ROWS / 2,
        }
    }

    /// Convenience constructor for isolated unit tests without a shared service.
    #[cfg(test)]
    pub(crate) fn new(root: PathBuf) -> Self {
        Self::new_with_service(root, None)
    }

    /// Initializes the controller lazily sharing `service` with `GitPanel`.
    pub(crate) fn new_with_service(root: PathBuf, service: Option<std::sync::Arc<kode_git::SharedGitService>>) -> Self {
        let mut controller = Self::new_lazy(root, service);
        let dir = controller.service.as_deref().map(|s| s.dirs().worktree_root.clone())
            .or_else(|| kode_git::resolve_git_dirs_in_ancestors(&controller.root).ok().map(|d| d.worktree_root));
        controller.repo = dir.and_then(|d| GitCliRepo::open(&d).ok());
        if controller.repo.is_some() { let _ = controller.refresh(); }
        controller
    }

    /// Creates a pure in-memory Git Log placeholder with zero Git subprocesses on cold start.
    pub(crate) fn new_lazy(
        root: PathBuf,
        service: Option<std::sync::Arc<kode_git::SharedGitService>>,
    ) -> Self {
        let repo_name = root.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("workspace").to_owned();
        Self {
            root, repo_name, repo: None, refs: Vec::new(),
            paginator: GraphPaginator::new(GitLogFilter::default(), DEFAULT_PAGE_SIZE),
            graph_scroll_offset: 0, details_scroll_offset: 0, selected_handle: None,
            selected_details: None, collapsed_dirs: BTreeSet::new(), tree_mode: true,
            console: GitConsoleLog::default(), service, diff_doc: None,
            diff_layout: DiffViewLayout::SideBySide, diff_active_hunk: 0, diff_active_hunk_id: None,
            diff_scroll_row: 0, diff_viewport: diff::DiffViewViewportState::default(),
            diff_visible_rows: DEFAULT_DIFF_VISIBLE_ROWS, diff_file_list: Vec::new(),
            diff_file_index: 0, diff_snapshot_seq: 1, ignore_whitespace: false,
            last_error: None, w9: Wave9GitLogState::default(), e4: WpE4State::default(),
            async_git: async_git::AsyncGitState::default(),
        }
    }

    /// Installs the background-opened repository handle and shared service without loading history.
    pub(crate) fn set_repo_and_service(&mut self, repo: Option<GitCliRepo>, service: Option<std::sync::Arc<kode_git::SharedGitService>>) {
        if let Some(svc) = service.as_deref() {
            self.repo_name = svc.repo_name().to_owned();
        }
        self.repo = repo;
        self.service = service;
        if self.async_git.load_requested && (self.repo.is_some() || self.service.is_some()) {
            self.async_git.load_requested = false;
            self.ensure_loaded();
        }
    }

    /// Lazily opens `GitCliRepo` from the enclosing repo root so subdirectory opens stay wired.
    pub(crate) fn ensure_repo(&mut self) -> Result<(), String> {
        if self.repo.is_none() {
            let dir = self.service.as_deref().map(|s| s.dirs().worktree_root.clone())
                .or_else(|| kode_git::resolve_git_dirs_in_ancestors(&self.root).ok().map(|d| d.worktree_root));
            self.repo = dir.and_then(|d| GitCliRepo::open(&d).ok());
        }
        if self.repo.is_none() {
            let msg = crate::workbench_app::i18n::tr("git-repo-unavailable");
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        Ok(())
    }

    /// Lazily schedules refs and the first commit graph page off the UI thread.
    pub(crate) fn ensure_loaded(&mut self) {
        if self.repo.is_none() && self.service.is_none() {
            self.async_git.load_requested = true;
            return;
        }
        if self.refs.is_empty() && self.paginator.commits().is_empty() {
            self.spawn_initial_load_async();
        }
    }

    /// Reloads refs and the first commit graph page while logging a sanitized console entry.
    pub(crate) fn refresh(&mut self) -> Result<(), String> {
        let started = Instant::now();
        self.ensure_repo()?;
        let repo = self.repo.as_ref().ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        match load_refs(repo) {
            Ok(refs) => self.refs = refs,
            Err(error) => {
                let message = error.to_string();
                self.record_console("git for-each-ref", started, Some(1), &message);
                self.last_error = Some(message.clone());
                return Err(message);
            }
        }
        let filter = self.paginator.filter().clone();
        self.paginator.reset_with_filter(filter);
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        match self.paginator.load_next_page(repo) {
            Ok(_) => {
                self.record_console("git log --topo-order", started, Some(0), "");
                self.last_error = None;
                self.sync_w9_snapshot();
                self.sync_head_meta_from_commits();
                self.spawn_head_metadata_refresh();
                self.spawn_merged_refs_refresh();
                if let Some(first) = self.paginator.commits().first() {
                    let handle = first.handle;
                    let _ = self.select_commit(handle);
                } else {
                    self.selected_handle = None;
                    self.selected_details = None;
                    self.w9.virtual_row_selected = false;
                    self.w9.commit_menu = None;
                    self.w9.destructive_guard = None;
                }
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                self.record_console("git log --topo-order", started, Some(1), &message);
                self.last_error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Dispatches a non-blocking `git fetch --prune` audit action on the background worker.
    pub(crate) fn fetch(&mut self) -> Result<(), String> {
        self.spawn_fetch_async()
    }

    /// Appends the next graph page while preserving active lane continuity and exposing new rows.
    pub(crate) fn load_more(&mut self) -> Result<(), String> {
        let started = Instant::now();
        self.ensure_repo()?;
        let repo = self.repo.as_ref().ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        let prev_len = self.paginator.commits().len();
        match self.paginator.load_next_page(repo) {
            Ok(_) => {
                let new_len = self.paginator.commits().len();
                if new_len > prev_len {
                    self.graph_scroll_offset = prev_len;
                    self.e4.next_batch_size =
                        kode_git::next_doubling_batch(self.e4.next_batch_size);
                }
                self.record_console("git log (next page)", started, Some(0), "");
                Ok(())
            }
            Err(error) => {
                let msg = error.to_string();
                self.record_console("git log (next page)", started, Some(1), &msg);
                Err(msg)
            }
        }
    }

    /// Scrolls the commit graph viewport offset by `delta` rows, clamped to loaded commits.
    pub(crate) fn scroll_graph(&mut self, delta: isize) {
        let max_offset = self.paginator.commits().len().saturating_sub(1);
        let next = self.graph_scroll_offset.saturating_add_signed(delta);
        self.graph_scroll_offset = next.min(max_offset);
        if delta > 0 {
            let _ = self.maybe_prefetch_more(Self::default_page_rows());
        }
    }

    /// Scrolls the commit changed-files details viewport offset by `delta` rows.
    pub(crate) fn scroll_details(&mut self, delta: isize) {
        let count = self.current_file_nodes().len();
        let max_offset = count.saturating_sub(1);
        let next = self.details_scroll_offset.saturating_add_signed(delta);
        self.details_scroll_offset = next.min(max_offset);
    }

    /// Selects the commit currently targeted by `HEAD` if present in the loaded graph.
    pub(crate) fn locate_head(&mut self) -> Result<(), String> {
        let head_target = self
            .refs
            .iter()
            .find(|r| r.kind == kode_git::GitRefKind::Head)
            .and_then(|r| r.target.clone());
        let Some(target) = head_target else {
            return Ok(());
        };
        if let Some(handle) = self.paginator.handles().handle_of(&target) {
            if let Some(index) = self
                .paginator
                .commits()
                .iter()
                .position(|commit| commit.handle == handle)
            {
                let window = Self::default_page_rows();
                if index < self.graph_scroll_offset || index >= self.graph_scroll_offset + window {
                    self.graph_scroll_offset = index;
                }
            }
            return self.select_commit(handle);
        }
        self.select_branch_filter(None)
    }

    /// Loads details and changed-file diffstat for a commit handle from the paginator registry.
    pub(crate) fn select_commit(&mut self, handle: CommitHandle) -> Result<(), String> {
        self.select_commit_with_parent(handle, 0)
    }

    /// Reloads selected commit details against a specific merge parent index.
    pub(crate) fn select_parent(&mut self, parent_index: usize) -> Result<(), String> {
        let Some(handle) = self.selected_handle else {
            return Ok(());
        };
        self.select_commit_with_parent(handle, parent_index)
    }

    fn select_commit_with_parent(
        &mut self,
        handle: CommitHandle,
        parent_index: usize,
    ) -> Result<(), String> {
        if handle == VIRTUAL_UNCOMMITTED_HANDLE {
            return self.select_virtual_uncommitted();
        }
        let started = Instant::now();
        self.ensure_repo()?;
        let repo = self.repo.as_ref().ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        let Some(oid) = self.paginator.handles().resolve(handle).cloned() else {
            return Err("selected commit is no longer loaded".to_owned());
        };
        match load_commit_details(repo, &oid, parent_index) {
            Ok(details) => {
                self.w9.virtual_row_selected = false;
                self.selected_handle = Some(handle);
                self.selected_details = Some(details);
                self.collapsed_dirs.clear();
                self.details_scroll_offset = 0;
                self.record_console("git show --no-patch", started, Some(0), "");
                Ok(())
            }
            Err(error) => {
                let msg = error.to_string();
                self.record_console("git show --no-patch", started, Some(1), &msg);
                Err(msg)
            }
        }
    }

    /// Selects a branch/tag row from the left ref tree by index and reloads the filtered graph.
    pub(crate) fn select_ref_index(&mut self, index: usize) -> Result<(), String> {
        let Some(entry) = self.refs.get(index) else {
            return Ok(());
        };
        let branch = if entry.kind == kode_git::GitRefKind::Head {
            None
        } else {
            Some(entry.name.clone())
        };
        self.select_branch_filter(branch)
    }

    fn select_branch_filter(&mut self, branch: Option<String>) -> Result<(), String> {
        let mut filter = self.paginator.filter().clone();
        filter.branch = branch;
        self.paginator.reset_with_filter(filter);
        self.refresh_page_only()
    }

    /// Toggles regex (`.*`) matching on the Git log filter and reloads the graph.
    pub(crate) fn toggle_regex(&mut self) -> Result<(), String> {
        let mut filter = self.paginator.filter().clone();
        filter.regex = !filter.regex;
        self.paginator.reset_with_filter(filter);
        self.refresh_page_only()
    }

    /// Toggles case-sensitive (`Cc`) matching on the Git log filter and reloads the graph.
    pub(crate) fn toggle_case(&mut self) -> Result<(), String> {
        let mut filter = self.paginator.filter().clone();
        filter.case_sensitive = !filter.case_sensitive;
        self.paginator.reset_with_filter(filter);
        self.refresh_page_only()
    }

    /// Clears all active Git log filters and reloads the full history slice.
    pub(crate) fn clear_filters(&mut self) -> Result<(), String> {
        self.clear_all_filters_inner()
    }

    /// Updates the Git log message/hash text filter and reloads the first page.
    pub(crate) fn set_text_filter(&mut self, query: &str) -> Result<(), String> {
        let mut filter = self.paginator.filter().clone();
        filter.query = query.trim().to_owned();
        self.paginator.reset_with_filter(filter);
        self.refresh_page_only()
    }

    fn refresh_page_only(&mut self) -> Result<(), String> {
        let started = Instant::now();
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.ensure_repo()?;
        let repo = self.repo.as_ref().ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        match self.paginator.load_next_page(repo) {
            Ok(_) => {
                self.record_console("git log (filtered)", started, Some(0), "");
                if let Some(first) = self.paginator.commits().first() {
                    let handle = first.handle;
                    let _ = self.select_commit(handle);
                } else {
                    self.selected_handle = None;
                    self.selected_details = None;
                    self.w9.virtual_row_selected = false;
                    self.w9.commit_menu = None;
                    self.w9.destructive_guard = None;
                }
                Ok(())
            }
            Err(error) => {
                let msg = error.to_string();
                self.record_console("git log (filtered)", started, Some(1), &msg);
                Err(msg)
            }
        }
    }

    /// Projects the 3-pane bottom Git Log and Console view for emission.
    pub(crate) fn git_log_projection(&self) -> GitLogViewData {
        let file_nodes = self.current_file_nodes();
        let graph_scroll_offset = self
            .graph_scroll_offset
            .min(self.paginator.commits().len().saturating_sub(1));
        let details_scroll_offset = self
            .details_scroll_offset
            .min(file_nodes.len().saturating_sub(1));
        let commits = self.paginator.commits().to_vec();
        let graph_rows = compute_graph_layouts(&commits);
        let active_filter_count = self.active_filter_count();
        let filter_candidates = self.build_filter_candidates();
        let repo_op_banner = self.repo_op_banner();
        let head_branch = self.head_branch_name();
        GitLogViewData {
            available: self.repo.is_some(),
            loading: self.async_git.initial_load_in_flight,
            refs: self.refs.clone(),
            filter: self.paginator.filter().clone(),
            commits,
            graph_rows,
            has_more: self.paginator.has_more(),
            max_lanes: self.paginator.max_lane_count(),
            graph_scroll_offset,
            details_scroll_offset,
            selected_handle: self.selected_handle,
            selected_details: self.selected_details.clone(),
            tree_mode: self.tree_mode,
            file_nodes,
            console_entries: match self.service.as_deref() {
                Some(svc) => svc.console_snapshot().entries().iter().cloned().collect(),
                None => self.console.entries().iter().cloned().collect(),
            },
            repo_gen: self.w9.repo_gen,
            virtual_uncommitted: self.w9.virtual_uncommitted.clone(),
            virtual_row_selected: self.w9.virtual_row_selected,
            active_dropdown: self.w9.active_dropdown,
            active_filter_count,
            filter_candidates,
            repo_op_state: self.w9.repo_op_state,
            repo_op_banner,
            commit_menu: self.w9.commit_menu.clone(),
            destructive_guard: self.w9.destructive_guard.clone(),
            placement: self.e4.placement,
            hovered_edge: self.e4.hovered_edge.clone(),
            overflow_ref_popover: self.e4.overflow_ref_popover.clone(),
            head_branch,
        }
    }

    /// Returns recorded console entry count for wheel clamping.
    pub(crate) fn console_count(&self) -> usize {
        match self.service.as_deref() {
            Some(svc) => svc.console_snapshot().len(),
            None => self.console.entries().len(),
        }
    }

    fn current_file_nodes(&self) -> Vec<CommitFileTreeNode> {
        if self.w9.virtual_row_selected
            && let Some(row) = self.w9.virtual_uncommitted.as_ref()
        {
            return build_virtual_file_tree(row, self.tree_mode, &self.collapsed_dirs);
        }
        let files: &[CommitChangedFile] = self
            .selected_details
            .as_ref()
            .map_or(&[], |details| details.files.as_slice());
        if self.tree_mode {
            build_commit_file_tree(files, &self.collapsed_dirs)
        } else {
            flatten_commit_files(files)
        }
    }
}
