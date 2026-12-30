// @author kongweiguang

//! Stateful controller owning the 3-mode Diff viewer and 3-pane bottom Git Log panel.

mod async_git;
mod branch_and_tag_ops;
pub(crate) mod console_log;
mod context_menu;
mod dd14_state;
mod diff;
mod filter_and_actions;
mod filters;
pub(crate) mod hunk_ops;
mod lane_navigation;
mod p9w4_helpers;
pub(crate) mod reveal;
mod stash_modal;
use self::p9w4_helpers as file_nodes;
#[cfg(test)] mod tests;
mod types;
mod virtual_row;
mod w25_actions;
mod w25_helpers;

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use kode_git::{CommitDetails, CommitFileTreeNode, CommitHandle, DiffDocument, DiffViewLayout, GitCliRepo, GitConsoleLog, GitLogFilter, GitRefEntry, GraphPaginator, HunkId, INITIAL_LOG_BATCH, load_commit_details, load_refs};
pub(crate) use self::context_menu::CommitMenuExecution;
use self::diff::DEFAULT_DIFF_VISIBLE_ROWS;
pub(crate) use self::diff::DIFF_HORIZONTAL_SCROLL_COLS;
use self::filter_and_actions::Wave9GitLogState;
pub(crate) use self::lane_navigation::GitDetailsTab;
#[allow(unused_imports, reason = "Re-exported for UI placement toggle and debounce tests")]
pub(crate) use self::lane_navigation::LogPlacement;
use self::lane_navigation::WpE4State;
pub(crate) use self::types::{DiffViewData, GitLogViewData};
use self::virtual_row::{VIRTUAL_UNCOMMITTED_HANDLE, compute_graph_layouts};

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
    filter_generation: u64,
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
    pub(crate) fn new_with_service(
        root: PathBuf,
        service: Option<std::sync::Arc<kode_git::SharedGitService>>,
    ) -> Self {
        let mut controller = Self::new_lazy(root, service);
        let dir = controller
            .service
            .as_deref()
            .map(|s| s.dirs().worktree_root.clone())
            .or_else(|| {
                kode_git::resolve_git_dirs_in_ancestors(&controller.root)
                    .ok()
                    .map(|d| d.worktree_root)
            });
        controller.repo = dir.and_then(|d| GitCliRepo::open(&d).ok());
        if controller.repo.is_some() {
            let _ = controller.refresh();
        }
        controller
    }

    /// Creates a pure in-memory Git Log placeholder with zero Git subprocesses on cold start.
    pub(crate) fn new_lazy(
        root: PathBuf,
        service: Option<std::sync::Arc<kode_git::SharedGitService>>,
    ) -> Self {
        let repo_name = root
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("workspace")
            .to_owned();
        let e4 = WpE4State {
            workspace_root: root.clone(),
            ..WpE4State::default()
        };
        Self {
            root,
            repo_name,
            repo: None,
            refs: Vec::new(),
            paginator: GraphPaginator::new(GitLogFilter::default(), DEFAULT_PAGE_SIZE),
            graph_scroll_offset: 0,
            details_scroll_offset: 0,
            selected_handle: None,
            selected_details: None,
            collapsed_dirs: BTreeSet::new(),
            tree_mode: true,
            console: GitConsoleLog::new(console_log::CONSOLE_RING_CAP),
            service,
            diff_doc: None,
            diff_layout: DiffViewLayout::SideBySide,
            diff_active_hunk: 0,
            diff_active_hunk_id: None,
            diff_scroll_row: 0,
            diff_viewport: diff::DiffViewViewportState::default(),
            diff_visible_rows: DEFAULT_DIFF_VISIBLE_ROWS,
            diff_file_list: Vec::new(),
            diff_file_index: 0,
            diff_snapshot_seq: 1,
            ignore_whitespace: false,
            last_error: None,
            w9: Wave9GitLogState::default(),
            e4,
            filter_generation: 0,
            async_git: async_git::AsyncGitState::default(),
        }
    }

    /// Installs the background-opened repository handle and shared service without loading history.
    #[cfg(test)]
    pub(crate) fn set_repo_and_service(
        &mut self,
        repo: Option<GitCliRepo>,
        service: Option<std::sync::Arc<kode_git::SharedGitService>>,
    ) {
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
        file_nodes::ensure_repo(
            &self.root,
            self.service.as_deref(),
            &mut self.repo,
            &mut self.last_error,
        )
    }

    /// Lazily schedules refs and the first commit graph page off the UI thread.
    pub(crate) fn ensure_loaded(&mut self) {
        if self.repo.is_none() && self.service.is_none() { self.async_git.load_requested = true; return; }
        if self.refs.is_empty() && self.paginator.commits().is_empty() {
            self.spawn_initial_load_async();
        }
    }

    /// Reloads refs and the first commit graph page while logging a sanitized console entry.
    pub(crate) fn refresh(&mut self) -> Result<(), String> {
        let started = Instant::now();
        self.ensure_repo()?;
        let filter = self.paginator.filter().clone();
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        match load_refs(repo) {
            Ok(refs) => self.refs = refs,
            Err(error) => {
                let message = error.to_string();
                self.record_console("git for-each-ref", started, Some(1), &message);
                self.last_error = Some(message.clone());
                return Err(message);
            }
        }
        match self.paginator.load_next_page(repo) {
            Ok(_) => {
                self.record_console("git log --topo-order", started, Some(0), "");
                self.last_error = None;
                self.sync_w9_snapshot();
                self.record_seen_candidates();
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
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        let Some(oid) = self.paginator.handles().resolve(handle).cloned() else {
            return Err("selected commit is no longer loaded".to_owned());
        };
        let owned_repo = self
            .e4
            .commit_repos
            .get(&handle)
            .filter(|meta| meta.root != repo.worktree_dir())
            .and_then(|meta| GitCliRepo::open(&meta.root).ok());
        let active_repo = owned_repo.as_ref().unwrap_or(repo);
        match load_commit_details(active_repo, &oid, parent_index) {
            Ok(details) => {
                self.w9.virtual_row_selected = false;
                self.selected_handle = Some(handle);
                self.selected_details = Some(details);
                self.record_seen_candidates();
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

    fn select_branch_filter(&mut self, branch: Option<String>) -> Result<(), String> {
        let mut filter = self.paginator.filter().clone();
        filter.branch = branch;
        self.reset_paginator_filter(filter);
        self.refresh_page_only()
    }

    /// Clears all active Git log filters and reloads the full history slice.
    #[cfg(test)]
    pub(crate) fn clear_filters(&mut self) -> Result<(), String> {
        self.clear_all_filters_inner()
    }

    /// Updates the Git log message/hash text filter and reloads the first page.
    pub(crate) fn set_text_filter(&mut self, query: &str) -> Result<(), String> {
        let mut filter = self.paginator.filter().clone();
        filter.query = query.trim().to_owned();
        self.reset_paginator_filter(filter);
        self.refresh_page_only()
    }

    fn refresh_page_only(&mut self) -> Result<(), String> {
        let started = Instant::now();
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.ensure_repo()?;
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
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
        let mut commits = self.paginator.commits().to_vec();
        if self.w9.sort_order.is_oldest_first() {
            commits.reverse();
        }
        let graph_rows = compute_graph_layouts(&commits);
        let active_filter_count = self.active_filter_count();
        let filter_candidates = self.build_filter_candidates();
        let repo_op_banner = self.repo_op_banner();
        let head_branch = self.head_branch_name();
        GitLogViewData {
            available: self.repo.is_some(),
            loading: self.async_git.initial_load_in_flight,
            refs: self.refs.clone(),
            filter: self.active_filter().clone(),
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
            active_date_preset: self.w9.active_date_preset,
            active_filter_count,
            filter_popover_query: self.w9.filter_popover_query.clone(),
            filter_candidates,
            last_error: self.last_error.clone(),
            repo_op_state: self.w9.repo_op_state,
            repo_op_banner,
            commit_menu: self.w9.commit_menu.clone(),
            destructive_guard: self.w9.destructive_guard.clone(),
            placement: self.e4.placement,
            hovered_edge: self.e4.hovered_edge.clone(),
            overflow_ref_popover: self.e4.overflow_ref_popover.clone(),
            head_branch,
            loading_more: self.async_git.load_more_in_flight.is_some(),
            load_more_failed: self.async_git.load_more_failed,
            collapsed_ref_groups: self.collapsed_ref_groups(),
            details_tab: self.e4.details_tab,
            group_by_repo: self.e4.group_by_repo,
            origin_collapsed: self.e4.origin_collapsed,
            expanded_log_repos: self.e4.expanded_log_repos.clone(),
            repo_name: self.repo_name.clone(),
            commit_repo_names: self
                .e4
                .commit_repos
                .iter()
                .map(|(&h, meta)| (h, meta.name.clone()))
                .collect(),
            all_repo_names: self.e4.all_repo_names.clone(),
            selected_repo_section: self.e4.selected_repo_section,
            tag_prompt: self.w9.tag_prompt.clone(),
            favorites_only: self.w9.favorites_only,
            sort_order: self.w9.sort_order,
            branch_menu: self.w9.branch_menu.clone(),
            branch_delete_confirm: self.w9.branch_delete_confirm.clone(),
            console_tab_hidden: self.w9.console_tab_hidden,
            selected_ref_index: self.w9.selected_ref_index,
            reset_modal: self.w9.reset_modal.clone(),
            reword_prompt: self.w9.reword_prompt.clone(),
            stash_modal: self.w9.stash_modal.clone(),
        }
    }

    fn current_file_nodes(&self) -> Vec<CommitFileTreeNode> {
        file_nodes::project_file_nodes(file_nodes::FileNodesInput {
            details: self.selected_details.as_ref(),
            uncommitted: self.w9.virtual_uncommitted.as_ref(),
            virtual_row_selected: self.w9.virtual_row_selected,
            tree_mode: self.tree_mode,
            collapsed_dirs: &self.collapsed_dirs,
        })
    }
}
