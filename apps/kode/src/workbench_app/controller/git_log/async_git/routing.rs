// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking, generation-fenced Git Log routing, repo retargeting, and commit details loading.
//!
//! Ensures every interactive UI action (Git Log toggle, Refresh, Commit click, Branch filter click,
//! Regex/Case/Clear filter, multi-repo switch) returns immediately on the UI thread with stale
//! background completions discarded via `(req_gen, repo_root)`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use kode_git::{CommitDetails, CommitHandle, GitCliRepo, SharedGitService, load_commit_details};

use super::{AsyncGitEvent, AsyncGitPollResult, AsyncGitState, InitialLoadPayload};
use crate::workbench_app::controller::git_log::GitLogController;
use crate::workbench_app::controller::git_log::virtual_row::VIRTUAL_UNCOMMITTED_HANDLE;

/// Completed background commit-details read fenced by `(req_gen, repo_root, handle)`.
pub(in crate::workbench_app::controller::git_log) struct CommitDetailsPayload {
    pub(super) req_gen: u64,
    pub(super) repo_root: PathBuf,
    pub(super) handle: CommitHandle,
    pub(super) started: Instant,
    pub(super) result: Result<CommitDetails, String>,
}

impl GitLogController {
    /// Returns the currently selected commit handle without blocking.
    pub(crate) const fn selected_handle_for_ui(&self) -> Option<CommitHandle> {
        self.selected_handle
    }

    /// Retargets Git Log to another discovered repository and kicks off an async reload.
    pub(crate) fn retarget_repo_async(
        &mut self,
        repo_root: PathBuf,
        service: Option<Arc<SharedGitService>>,
    ) {
        let name = repo_root
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("repo")
            .to_owned();
        self.root = repo_root.clone();
        self.repo_name = name;
        self.service = service;
        self.repo = None;
        self.refs.clear();
        self.selected_handle = None;
        self.selected_details = None;
        self.e4.commit_repos.clear();
        if !self.e4.initial_retarget_seen && repo_root.starts_with(&self.e4.workspace_root) {
            self.e4.initial_retarget_seen = true;
            self.e4.repo_filter_root = None;
            self.e4.selected_repo_section = None;
        } else {
            self.e4.initial_retarget_seen = true;
            self.e4.repo_filter_root = Some(repo_root);
        }
        self.w9.virtual_uncommitted = None;
        self.w9.virtual_row_selected = false;
        self.w9.active_dropdown = super::super::filters::GitLogFilterDropdown::None;
        self.w9.active_date_preset = super::super::filters::DatePreset::All;
        self.w9.known_authors.clear();
        self.w9.known_paths.clear();
        self.w9.commit_menu = None;
        self.w9.destructive_guard = None;
        self.w9.reset_modal = None;
        self.w9.reword_prompt = None;
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.last_error = None;
        let filter = self.paginator.filter().clone();
        self.reset_paginator_filter(filter);
        self.async_git.latest_details_gen = self.async_git.latest_details_gen.wrapping_add(1);
        self.spawn_log_reload_async();
    }

    /// Clears Git Log state cleanly when a workspace has zero discovered repositories.
    pub(crate) fn clear_repo_none(&mut self) {
        self.async_git.latest_log_gen = self.async_git.latest_log_gen.wrapping_add(1);
        self.async_git.latest_details_gen = self.async_git.latest_details_gen.wrapping_add(1);
        self.async_git.initial_load_in_flight = false;
        self.async_git.load_requested = false;
        self.service = None;
        self.repo = None;
        self.refs.clear();
        self.selected_handle = None;
        self.selected_details = None;
        self.e4.commit_repos.clear();
        self.e4.all_repo_names.clear();
        self.e4.discovered_repos.clear();
        self.e4.repo_filter_root = None;
        self.e4.selected_repo_section = None;
        self.w9.virtual_uncommitted = None;
        self.w9.virtual_row_selected = false;
        self.w9.active_dropdown = super::super::filters::GitLogFilterDropdown::None;
        self.w9.active_date_preset = super::super::filters::DatePreset::All;
        self.w9.known_authors.clear();
        self.w9.known_paths.clear();
        self.w9.commit_menu = None;
        self.w9.reset_modal = None;
        self.w9.reword_prompt = None;
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.last_error = None;
        let filter = self.paginator.filter().clone();
        self.reset_paginator_filter(filter);
    }

    /// Non-blocking refresh entry point for UI buttons and rapid panel toggles.
    pub(crate) fn refresh_async(&mut self) {
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        let filter = self.paginator.filter().clone();
        self.reset_paginator_filter(filter);
        self.spawn_log_reload_async();
    }

    /// Invalidates stale Git Log data and refreshes any live Diff tab after a commit succeeds.
    ///
    /// Skips unrelated repos in multi-repo mode as well as immutable `CommitVsParent` and
    /// standalone file-vs-file diffs so only views affected by the new `HEAD`/`Index` reload.
    pub(crate) fn refresh_after_commit_async(&mut self, committed_root: Option<&std::path::Path>) {
        if let Some(root) = committed_root {
            let current = self.current_repo_root();
            if root != current && root != self.root {
                return;
            }
        }
        self.refresh_async();
        if self.e4.standalone_diff_sides.is_some() {
            return;
        }
        let target = self.active_diff_target().filter(|(_, mode)| {
            matches!(
                mode,
                kode_git::DiffCompareMode::HeadVsIndex
                    | kode_git::DiffCompareMode::HeadVsWorktree
                    | kode_git::DiffCompareMode::IndexVsWorktree
                    | kode_git::DiffCompareMode::Conflict
            )
        });
        if let Some((path, mode)) = target {
            let _ = self.open_diff_path(&path, mode);
        }
    }

    /// Ensures the initial page loads asynchronously without blocking or duplicating active work.
    pub(crate) fn ensure_loaded_or_refresh_async(&mut self) {
        if self.repo.is_none() && self.service.is_none() {
            self.async_git.load_requested = true;
            return;
        }
        if !self.async_git.initial_load_in_flight
            && (self.refs.is_empty() && self.paginator.commits().is_empty())
        {
            self.spawn_initial_load_async();
        }
    }

    /// Selects a commit handle immediately and loads its diff details on a background worker.
    pub(crate) fn select_commit_async(&mut self, handle: CommitHandle, parent_index: usize) {
        if handle == VIRTUAL_UNCOMMITTED_HANDLE {
            let _ = self.select_virtual_uncommitted();
            return;
        }
        let Some(oid) = self.paginator.handles().resolve(handle).cloned() else {
            return;
        };
        self.w9.virtual_row_selected = false;
        self.selected_handle = Some(handle);
        self.collapsed_dirs.clear();
        self.details_scroll_offset = 0;
        self.async_git.latest_details_gen = self.async_git.latest_details_gen.wrapping_add(1);
        let req_gen = self.async_git.latest_details_gen;
        self.async_git
            .details_cancel_gen
            .store(req_gen, std::sync::atomic::Ordering::Release);
        let cancel_gen = Arc::clone(&self.async_git.details_cancel_gen);
        let root = self.commit_repo_root_for(handle);
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let spawn = std::thread::Builder::new()
            .name("kode-git-details".to_owned())
            .spawn(move || {
                let started = Instant::now();
                if cancel_gen.load(std::sync::atomic::Ordering::Acquire) != req_gen {
                    return;
                }
                let result = GitCliRepo::open(&root)
                    .map_err(|e| e.to_string())
                    .and_then(|repo| {
                        load_commit_details(&repo, &oid, parent_index).map_err(|e| e.to_string())
                    });
                AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::CommitDetails(Box::new(CommitDetailsPayload {
                        req_gen,
                        repo_root: root,
                        handle,
                        started,
                        result,
                    })),
                );
            });
        if spawn.is_err() {
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
        }
    }

    /// Selects a branch/tag row in the left refs pane and reloads the graph asynchronously.
    pub(crate) fn select_ref_index_async(&mut self, index: usize) {
        if self.handle_ref_sentinel_payload(index as u64) {
            return;
        }
        let Some(entry) = self.refs.get(index) else {
            return;
        };
        self.w9.selected_ref_index = Some(index);
        let mut filter = self.paginator.filter().clone();
        filter.branch = super::super::p9w4_helpers::branch_filter_for_ref(entry);
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    fn handle_ref_sentinel_payload(&mut self, raw: u64) -> bool {
        use super::super::p9w4_helpers as h;
        match raw {
            h::REF_TOGGLE_GROUP_BY_REPO_PAYLOAD => self.toggle_group_by_repo(),
            h::REF_TOGGLE_ORIGIN_PAYLOAD => self.toggle_origin_collapsed(),
            h::REF_EXPAND_ALL_GROUPS_PAYLOAD => self.expand_all_ref_groups(),
            h::REF_COLLAPSE_ALL_GROUPS_PAYLOAD => self.collapse_all_ref_groups(),
            h::REF_TOGGLE_FAVORITES_ONLY_PAYLOAD => self.toggle_favorites_only(),
            h::REF_TOGGLE_SORT_ORDER_PAYLOAD => self.toggle_sort_order(),
            h::REF_DELETE_SELECTED_PAYLOAD => {
                if let Err(err) = self.request_delete_selected_ref() {
                    self.async_git.pending_notices.push_back(err);
                }
            }
            h::REF_CLOSE_BRANCH_MENU_PAYLOAD => self.close_branch_menu(),
            h::REF_CONFIRM_BRANCH_DELETE_PAYLOAD => match self.confirm_branch_delete() {
                Ok(notice) | Err(notice) => self.async_git.pending_notices.push_back(notice),
            },
            h::REF_CANCEL_BRANCH_DELETE_PAYLOAD => self.cancel_branch_delete(),
            h::REF_CONFIRM_TAG_PROMPT_PAYLOAD => match self.confirm_tag_prompt() {
                Ok(notice) | Err(notice) => self.async_git.pending_notices.push_back(notice),
            },
            h::REF_CANCEL_TAG_PROMPT_PAYLOAD => self.cancel_tag_prompt(),
            h::REF_HIDE_CONSOLE_TAB_PAYLOAD => self.hide_console_tab(),
            h::REF_SHOW_CONSOLE_TAB_PAYLOAD => self.show_console_tab(),
            super::super::w25_helpers::REF_CANCEL_RESET_MODAL_PAYLOAD => self.cancel_reset_modal(),
            super::super::w25_helpers::REF_CONFIRM_RESET_MODAL_PAYLOAD => {
                match self.confirm_reset_modal() {
                    Ok(super::super::context_menu::CommitMenuExecution::Completed { notice })
                    | Ok(super::super::context_menu::CommitMenuExecution::Rejected {
                        reason: notice,
                    }) if !notice.is_empty() => {
                        self.async_git.pending_notices.push_back(notice);
                    }
                    Err(err) => self.async_git.pending_notices.push_back(err),
                    _ => {}
                }
            }
            super::super::w25_helpers::REF_CANCEL_REWORD_PROMPT_PAYLOAD => {
                self.cancel_reword_prompt();
            }
            super::super::w25_helpers::REF_CONFIRM_REWORD_PROMPT_PAYLOAD => {
                match self.confirm_reword_prompt() {
                    Ok(notice) | Err(notice) => self.async_git.pending_notices.push_back(notice),
                }
            }
            _ => return self.handle_ref_range_sentinel(raw),
        }
        true
    }

    fn handle_ref_range_sentinel(&mut self, raw: u64) -> bool {
        use super::super::p9w4_helpers as h;
        if let Some(mode) = super::super::w25_helpers::ref_select_reset_mode_from_payload(raw) {
            self.select_reset_mode(mode);
            return true;
        }
        if let Some(action_raw) = h::ref_branch_menu_action_from_payload(raw) {
            if let Some(action) = crate::workbench_app::emit::bottom::git_log::log_models::BranchMenuAction::from_raw(action_raw)
                && let Err(err) = self.execute_branch_menu_action(action)
            {
                self.async_git.pending_notices.push_back(err);
            }
            return true;
        }
        if let Some(ref_idx) = h::ref_open_branch_menu_from_payload(raw) {
            if let Err(err) = self.open_branch_menu(ref_idx) {
                self.async_git.pending_notices.push_back(err);
            }
            return true;
        }
        if let Some((repo_idx, section)) = h::ref_repo_select_from_payload(raw) {
            if let Some((_, repo_root)) = self.e4.discovered_repos.get(repo_idx) {
                self.e4.repo_filter_root = Some(repo_root.clone());
                self.e4.selected_repo_section = Some((repo_idx, section));
                self.graph_scroll_offset = 0;
                self.details_scroll_offset = 0;
                self.spawn_log_reload_async();
            }
            return true;
        }
        if let Some(repo_idx) = h::ref_repo_index_from_expand_payload(raw) {
            self.toggle_log_repo_expanded(repo_idx);
            return true;
        }
        if let Some(kind) = Self::ref_group_from_collapse_payload(raw) {
            self.toggle_ref_group(kind);
            return true;
        }
        false
    }

    /// Toggles regex matching and reloads the commit graph asynchronously.
    pub(crate) fn toggle_regex_async(&mut self) {
        let mut filter = self.paginator.filter().clone();
        filter.regex = !filter.regex;
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    /// Toggles case sensitivity and reloads the commit graph asynchronously.
    pub(crate) fn toggle_case_async(&mut self) {
        let mut filter = self.paginator.filter().clone();
        filter.case_sensitive = !filter.case_sensitive;
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    /// Clears all active Git Log filters and reloads the merged multi-repo commit graph asynchronously.
    pub(crate) fn clear_filters_async(&mut self) {
        self.reset_w9_filters();
        self.w9.selected_ref_index = None;
        self.e4.repo_filter_root = None;
        self.e4.selected_repo_section = None;
        self.reset_paginator_filter(kode_git::GitLogFilter::default());
        self.graph_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    /// Applies a branch dropdown filter and reloads the graph asynchronously.
    pub(crate) fn select_branch_dropdown_async(&mut self, branch: Option<String>) {
        self.w9.active_dropdown = super::super::filters::GitLogFilterDropdown::None;
        let mut filter = self.paginator.filter().clone();
        filter.branch = branch.filter(|s| !s.trim().is_empty());
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    /// Applies an author dropdown filter and reloads the graph asynchronously.
    pub(crate) fn select_author_filter_async(&mut self, author: Option<String>) {
        self.w9.active_dropdown = super::super::filters::GitLogFilterDropdown::None;
        let mut filter = self.paginator.filter().clone();
        filter.author = author.filter(|s| !s.trim().is_empty());
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    /// Applies a date preset dropdown filter and reloads the graph asynchronously.
    pub(crate) fn select_date_preset_async(
        &mut self,
        preset: super::super::filters::DatePreset,
    ) {
        self.w9.active_dropdown = super::super::filters::GitLogFilterDropdown::None;
        self.w9.active_date_preset = preset;
        let mut filter = self.paginator.filter().clone();
        filter.date_from = preset.to_date_from(super::super::filters::current_epoch_secs());
        filter.date_to = None;
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    /// Applies a path dropdown filter and reloads the graph asynchronously.
    pub(crate) fn select_path_filter_async(&mut self, path: Option<String>) {
        self.w9.active_dropdown = super::super::filters::GitLogFilterDropdown::None;
        let mut filter = self.paginator.filter().clone();
        filter.path = path.filter(|s| !s.trim().is_empty());
        self.reset_paginator_filter(filter);
        self.graph_scroll_offset = 0;
        self.spawn_log_reload_async();
    }

    /// Spawns a non-blocking generation-fenced Git Log reload (cancels stale prior results).
    pub(crate) fn spawn_log_reload_async(&mut self) {
        self.spawn_log_job(false);
    }

    /// Applies one completed background Git Log reload when its generation and root still match.
    pub(super) fn finish_branch_log_reload(
        &mut self,
        payload: InitialLoadPayload,
    ) -> AsyncGitPollResult {
        if payload.req_gen != self.async_git.latest_log_gen || payload.repo_root != self.root {
            return AsyncGitPollResult::default();
        }
        self.async_git.initial_load_in_flight = false;
        if let Some(repo) = payload.repo {
            self.repo = Some(repo);
        }
        if let Some(error) = payload.error {
            self.last_error = Some(error);
            return AsyncGitPollResult {
                changed: true,
                refresh_panel: false,
            };
        }
        self.refs = payload.refs;
        self.paginator = payload.paginator;
        self.e4.commit_repos = payload.commit_repos;
        self.e4.all_repo_names = payload.all_repo_names;
        self.e4.discovered_repos = payload.discovered_repos;
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.selected_handle = payload.selected_handle;
        self.selected_details = payload.selected_details;
        self.last_error = None;
        self.sync_w9_snapshot();
        self.record_seen_candidates();
        self.sync_head_meta_from_commits();
        self.spawn_head_metadata_refresh();
        self.spawn_merged_refs_refresh();
        AsyncGitPollResult {
            changed: true,
            refresh_panel: false,
        }
    }

    /// Applies one completed background commit-details read when its generation still matches.
    pub(super) fn finish_commit_details(
        &mut self,
        payload: CommitDetailsPayload,
    ) -> AsyncGitPollResult {
        let expected_root = self.commit_repo_root_for(payload.handle);
        if payload.req_gen != self.async_git.latest_details_gen
            || payload.repo_root != expected_root
        {
            return AsyncGitPollResult::default();
        }
        match payload.result {
            Ok(details) => {
                self.w9.virtual_row_selected = false;
                self.selected_handle = Some(payload.handle);
                self.selected_details = Some(details);
                self.record_seen_candidates();
                self.collapsed_dirs.clear();
                self.details_scroll_offset = 0;
                self.record_console("git show --no-patch", payload.started, Some(0), "");
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: false,
                }
            }
            Err(msg) => {
                self.record_console("git show --no-patch", payload.started, Some(1), &msg);
                AsyncGitPollResult::default()
            }
        }
    }
}
