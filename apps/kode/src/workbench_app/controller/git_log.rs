// @author kongweiguang

//! Stateful controller owning the 3-mode Diff viewer and 3-pane bottom Git Log panel.

mod diff;
mod hunk_ops;
#[cfg(test)]
mod tests;
mod types;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kode_git::{
    CommitChangedFile, CommitDetails, CommitFileTreeNode, CommitHandle, DiffDocument,
    DiffViewLayout, GitCliRepo, GitConsoleLog, GitLogFilter, GitRefEntry, GraphPaginator, HunkId,
    build_commit_file_tree, flatten_commit_files, load_commit_details, load_refs,
};

use self::diff::DEFAULT_DIFF_VISIBLE_ROWS;
pub(crate) use self::types::{DiffViewData, GitLogViewData};

const DEFAULT_PAGE_SIZE: usize = 30;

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
    diff_doc: Option<DiffDocument>,
    diff_layout: DiffViewLayout,
    diff_active_hunk: usize,
    diff_active_hunk_id: Option<HunkId>,
    diff_scroll_row: usize,
    diff_visible_rows: usize,
    diff_file_list: Vec<(String, Option<String>)>,
    diff_file_index: usize,
    diff_snapshot_seq: u64,
    ignore_whitespace: bool,
    last_error: Option<String>,
}

impl GitLogController {
    /// Single source of truth for diff content rows, half-panes, gutters, and fold bars.
    pub(crate) const DIFF_ROW_HEIGHT_PX: f64 = diff::DIFF_ROW_HEIGHT_PX;
    /// Single source of truth for the Side-by-Side revision header bar height.
    pub(crate) const DIFF_HEADER_HEIGHT_PX: f64 = diff::DIFF_HEADER_HEIGHT_PX;
    /// Maximum commit graph rows emitted inside one virtual viewport window.
    pub(crate) const MAX_VISIBLE_GRAPH_COMMITS: usize = 8;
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

    /// Initializes the controller lazily without blocking startup on full history scans.
    pub(crate) fn new(root: PathBuf) -> Self {
        let repo_name = root
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("workspace")
            .to_owned();
        let repo = GitCliRepo::open(&root).ok();
        let mut controller = Self {
            root,
            repo_name,
            repo,
            refs: Vec::new(),
            paginator: GraphPaginator::new(GitLogFilter::default(), DEFAULT_PAGE_SIZE),
            graph_scroll_offset: 0,
            details_scroll_offset: 0,
            selected_handle: None,
            selected_details: None,
            collapsed_dirs: BTreeSet::new(),
            tree_mode: true,
            console: GitConsoleLog::default(),
            diff_doc: None,
            diff_layout: DiffViewLayout::SideBySide,
            diff_active_hunk: 0,
            diff_active_hunk_id: None,
            diff_scroll_row: 0,
            diff_visible_rows: DEFAULT_DIFF_VISIBLE_ROWS,
            diff_file_list: Vec::new(),
            diff_file_index: 0,
            diff_snapshot_seq: 1,
            ignore_whitespace: false,
            last_error: None,
        };
        if controller.repo.is_some() {
            let _ = controller.refresh();
        }
        controller
    }

    /// Reloads refs and the first commit graph page while logging a sanitized console entry.
    pub(crate) fn refresh(&mut self) -> Result<(), String> {
        let started = Instant::now();
        if self.repo.is_none() {
            self.repo = GitCliRepo::open(&self.root).ok();
        }
        let Some(repo) = self.repo.as_ref() else {
            self.last_error = Some("Git repository is unavailable".to_owned());
            return Err("Git repository is unavailable".to_owned());
        };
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
                if let Some(first) = self.paginator.commits().first() {
                    let handle = first.handle;
                    let _ = self.select_commit(handle);
                } else {
                    self.selected_handle = None;
                    self.selected_details = None;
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

    /// Executes a non-destructive `git fetch --prune` audit action and refreshes refs/log.
    pub(crate) fn fetch(&mut self) -> Result<(), String> {
        let started = Instant::now();
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["fetch", "--prune"])
            .output()
            .map_err(|error| {
                let msg = format!("git fetch failed to start: {error}");
                self.record_console("git fetch --prune", started, None, &msg);
                msg
            })?;
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        self.record_console("git fetch --prune", started, output.status.code(), &stderr);
        if !output.status.success() {
            let msg = if stderr.trim().is_empty() {
                "git fetch failed".to_owned()
            } else {
                kode_git::redact_sensitive_text(stderr.trim())
            };
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        self.refresh()
    }

    /// Appends the next graph page while preserving active lane continuity and exposing new rows.
    pub(crate) fn load_more(&mut self) -> Result<(), String> {
        let started = Instant::now();
        let Some(repo) = self.repo.as_ref() else {
            return Err("Git repository is unavailable".to_owned());
        };
        let prev_len = self.paginator.commits().len();
        match self.paginator.load_next_page(repo) {
            Ok(_) => {
                let new_len = self.paginator.commits().len();
                if new_len > prev_len && prev_len >= Self::MAX_VISIBLE_GRAPH_COMMITS {
                    self.graph_scroll_offset =
                        prev_len.min(new_len.saturating_sub(Self::MAX_VISIBLE_GRAPH_COMMITS));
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
                let window = Self::MAX_VISIBLE_GRAPH_COMMITS;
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
        let started = Instant::now();
        let Some(repo) = self.repo.as_ref() else {
            return Err("Git repository is unavailable".to_owned());
        };
        let Some(oid) = self.paginator.handles().resolve(handle).cloned() else {
            return Err("selected commit is no longer loaded".to_owned());
        };
        match load_commit_details(repo, &oid, parent_index) {
            Ok(details) => {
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
        self.paginator.reset_with_filter(GitLogFilter::default());
        self.refresh_page_only()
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
        let Some(repo) = self.repo.as_ref() else {
            return Err("Git repository is unavailable".to_owned());
        };
        match self.paginator.load_next_page(repo) {
            Ok(_) => {
                self.record_console("git log (filtered)", started, Some(0), "");
                if let Some(first) = self.paginator.commits().first() {
                    let handle = first.handle;
                    let _ = self.select_commit(handle);
                } else {
                    self.selected_handle = None;
                    self.selected_details = None;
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

    /// Toggles between collapsible folder tree and flat changed-file list.
    pub(crate) fn toggle_tree_flat(&mut self) {
        self.tree_mode = !self.tree_mode;
        self.details_scroll_offset = 0;
    }

    /// Toggles collapse state for one directory path inside the commit changed-files tree.
    pub(crate) fn toggle_dir(&mut self, path: &str) {
        if !self.collapsed_dirs.remove(path) {
            self.collapsed_dirs.insert(path.to_owned());
        }
        let max_offset = self.current_file_nodes().len().saturating_sub(1);
        self.details_scroll_offset = self.details_scroll_offset.min(max_offset);
    }

    /// Expands all directory nodes inside the commit changed-files tree.
    pub(crate) fn expand_all_dirs(&mut self) {
        self.collapsed_dirs.clear();
    }

    /// Collapses every directory node inside the commit changed-files tree.
    pub(crate) fn collapse_all_dirs(&mut self) {
        if let Some(details) = &self.selected_details {
            for file in &details.files {
                let mut prefix = String::new();
                let parts: Vec<&str> = file.path.split('/').collect();
                for seg in parts.iter().take(parts.len().saturating_sub(1)) {
                    if prefix.is_empty() {
                        prefix.push_str(seg);
                    } else {
                        prefix.push('/');
                        prefix.push_str(seg);
                    }
                    self.collapsed_dirs.insert(prefix.clone());
                }
            }
        }
        let max_offset = self.current_file_nodes().len().saturating_sub(1);
        self.details_scroll_offset = self.details_scroll_offset.min(max_offset);
    }

    /// Clears all retained entries from the bounded console ring buffer.
    pub(crate) fn clear_console(&mut self) {
        self.console.clear();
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
        GitLogViewData {
            available: self.repo.is_some(),
            refs: self.refs.clone(),
            filter: self.paginator.filter().clone(),
            commits: self.paginator.commits().to_vec(),
            has_more: self.paginator.has_more(),
            max_lanes: self.paginator.max_lane_count(),
            graph_scroll_offset,
            details_scroll_offset,
            selected_handle: self.selected_handle,
            selected_details: self.selected_details.clone(),
            tree_mode: self.tree_mode,
            file_nodes,
            console_entries: self.console.entries().iter().cloned().collect(),
        }
    }

    /// Returns loaded branch/tag count for wheel clamping.
    pub(crate) const fn ref_count(&self) -> usize {
        self.refs.len()
    }

    /// Returns recorded console entry count for wheel clamping.
    pub(crate) fn console_count(&self) -> usize {
        self.console.entries().len()
    }

    fn current_file_nodes(&self) -> Vec<CommitFileTreeNode> {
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

    fn record_console(
        &mut self,
        label: &str,
        started: Instant,
        exit_code: Option<i32>,
        stderr: &str,
    ) {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let duration_ms = started.elapsed().as_millis() as u64;
        let _ = self.console.record(
            timestamp_ms,
            self.repo_name.clone(),
            label,
            duration_ms,
            exit_code,
            stderr,
        );
    }
}
