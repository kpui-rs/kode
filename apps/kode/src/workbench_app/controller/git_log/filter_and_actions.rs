// @author kongweiguang

//! Wave 9 Git Log state container and methods: Virtual Row 0, 4 filter dropdowns, and context menu.

use kode_core::i18n::ArgValue;
use kode_git::{CommitHandle, GitLogFilter, RepoOpState, detect_repo_op_state};

use super::GitLogController;
use super::context_menu::{
    CommitContextMenuState, CommitMenuAction, CommitMenuExecution, DestructiveResetGuard,
    MenuActionPlan, RepoOpBannerModel, create_pre_reset_backup_ref, plan_abort_repo_op,
    plan_continue_repo_op, plan_menu_action, validate_reset_guard,
};
use std::collections::BTreeSet;

use super::filters::{
    DatePreset, FilterCandidateContext, FilterCandidates, GitLogFilterDropdown,
    cache_commit_authors, cache_touched_paths, collect_repo_folders, count_active_filters,
    current_epoch_secs,
};
use super::virtual_row::{
    VIRTUAL_UNCOMMITTED_HANDLE, VirtualUncommittedRow, WorkingTreeDiffRequest,
    capture_virtual_uncommitted,
};
use crate::workbench_app::i18n::{tr, tr_args};

/// Mutable Wave 9 state isolated cleanly from `GitLogController`'s core pagination fields.
#[derive(Clone, Debug)]
pub(super) struct Wave9GitLogState {
    pub(super) repo_gen: u64,
    pub(super) virtual_uncommitted: Option<VirtualUncommittedRow>,
    pub(super) virtual_row_selected: bool,
    pub(super) active_dropdown: GitLogFilterDropdown,
    pub(super) active_date_preset: DatePreset,
    pub(super) filter_popover_query: String,
    pub(super) known_authors: BTreeSet<String>,
    pub(super) known_paths: BTreeSet<String>,
    pub(super) repo_op_state: RepoOpState,
    pub(super) commit_menu: Option<CommitContextMenuState>,
    pub(super) destructive_guard: Option<DestructiveResetGuard>,
    pub(super) tag_prompt: Option<crate::workbench_app::emit::bottom::git_log::log_models::TagPromptState>,
    pub(super) favorites_only: bool,
    pub(super) sort_order: crate::workbench_app::emit::bottom::git_log::log_models::GitLogSortOrder,
    pub(super) branch_menu: Option<crate::workbench_app::emit::bottom::git_log::log_models::BranchMenuState>,
    pub(super) branch_delete_confirm: Option<crate::workbench_app::emit::bottom::git_log::log_models::BranchDeleteConfirmState>,
    pub(super) console_tab_hidden: bool,
    pub(super) selected_ref_index: Option<usize>,
    pub(super) reset_modal: Option<crate::workbench_app::emit::bottom::git_log::log_models::ResetBranchModalState>,
    pub(super) reword_prompt: Option<crate::workbench_app::emit::bottom::git_log::log_models::RewordPromptState>,
    pub(super) stash_modal: Option<crate::workbench_app::emit::bottom::git_log::log_models::StashModalState>,
}

impl Default for Wave9GitLogState {
    fn default() -> Self {
        Self {
            repo_gen: 1,
            virtual_uncommitted: None,
            virtual_row_selected: false,
            active_dropdown: GitLogFilterDropdown::None,
            active_date_preset: DatePreset::All,
            filter_popover_query: String::new(),
            known_authors: BTreeSet::new(),
            known_paths: BTreeSet::new(),
            repo_op_state: RepoOpState::Normal,
            commit_menu: None,
            destructive_guard: None,
            tag_prompt: None,
            favorites_only: false,
            sort_order: crate::workbench_app::emit::bottom::git_log::log_models::GitLogSortOrder::NewestFirst,
            branch_menu: None,
            branch_delete_confirm: None,
            console_tab_hidden: false,
            selected_ref_index: None,
            reset_modal: None,
            reword_prompt: None,
            stash_modal: None,
        }
    }
}

#[allow(
    dead_code,
    reason = "Snapshot generation and row accessors consumed by Git Log state tests."
)]
impl GitLogController {
    /// Returns the monotonic snapshot generation fencing Virtual Row 0 and commit context menus.
    pub(crate) const fn repo_gen(&self) -> u64 {
        self.w9.repo_gen
    }

    /// Returns the active uncommitted Virtual Row 0 snapshot when changes exist.
    pub(crate) const fn virtual_uncommitted(&self) -> Option<&VirtualUncommittedRow> {
        self.w9.virtual_uncommitted.as_ref()
    }

    /// Reports whether Virtual Row 0 (uncommitted changes) is currently selected.
    pub(crate) const fn is_virtual_row_selected(&self) -> bool {
        self.w9.virtual_row_selected
    }

    /// Returns the active filter dropdown popover.
    pub(crate) const fn active_filter_dropdown(&self) -> GitLogFilterDropdown {
        self.w9.active_dropdown
    }

    /// Returns the active relative date preset selected from the Date filter popover.
    pub(crate) const fn active_date_preset(&self) -> DatePreset {
        self.w9.active_date_preset
    }

    /// Merges currently loaded authors and touched paths into the bounded candidate caches.
    pub(super) fn record_seen_candidates(&mut self) {
        cache_commit_authors(&mut self.w9.known_authors, self.paginator.commits());
        cache_touched_paths(
            &mut self.w9.known_paths,
            self.selected_details.as_ref(),
            self.w9.virtual_uncommitted.as_ref(),
        );
    }

    /// Returns the active repository multi-step operation state.
    pub(crate) const fn repo_op_state(&self) -> RepoOpState {
        self.w9.repo_op_state
    }

    /// Returns the active right-click commit context menu state, if open.
    pub(crate) const fn commit_menu(&self) -> Option<&CommitContextMenuState> {
        self.w9.commit_menu.as_ref()
    }

    /// Returns the active destructive reset preflight guard, if awaiting confirmation.
    pub(crate) const fn destructive_guard(&self) -> Option<&DestructiveResetGuard> {
        self.w9.destructive_guard.as_ref()
    }

    /// Advances `repo_gen`, refreshes Virtual Row 0 and `RepoOpState`, and clears stale menus.
    pub(super) fn sync_w9_snapshot(&mut self) {
        self.w9.repo_gen = self.w9.repo_gen.saturating_add(1);
        let repo_gen = self.w9.repo_gen;
        if let Some(repo) = self.repo.as_ref() {
            self.w9.virtual_uncommitted = capture_virtual_uncommitted(repo, repo_gen);
            self.w9.repo_op_state = detect_repo_op_state(repo);
        } else {
            self.w9.virtual_uncommitted = None;
            self.w9.repo_op_state = RepoOpState::Normal;
        }
        if self.w9.virtual_uncommitted.is_none() {
            self.w9.virtual_row_selected = false;
        }
        self.w9.commit_menu = None;
        self.w9.destructive_guard = None;
        // Preserve in-progress reset/reword modals across same-repo background refreshes
        // so an unrelated reload never dismisses a dialog the user just opened.
        if let Some(modal) = self.w9.reset_modal.as_mut() {
            modal.repo_gen = repo_gen;
        }
        if let Some(prompt) = self.w9.reword_prompt.as_mut() {
            prompt.repo_gen = repo_gen;
        }
    }

    /// Selects Virtual Row 0 (uncommitted changes) if uncommitted changes exist in the current `repo_gen`.
    pub(crate) fn select_virtual_uncommitted(&mut self) -> Result<(), String> {
        if self.w9.virtual_uncommitted.is_none() {
            return Err(tr("git-no-uncommitted"));
        }
        self.w9.virtual_row_selected = true;
        self.selected_handle = Some(VIRTUAL_UNCOMMITTED_HANDLE);
        self.selected_details = None;
        self.collapsed_dirs.clear();
        self.details_scroll_offset = 0;
        Ok(())
    }

    /// Validates `expected_gen` and yields the working-tree diff request for one Virtual Row 0 file.
    pub(crate) fn virtual_row_diff_request(
        &self,
        file_index: usize,
        expected_gen: u64,
    ) -> Result<WorkingTreeDiffRequest, String> {
        let Some(row) = self.w9.virtual_uncommitted.as_ref() else {
            return Err(tr("git-no-uncommitted"));
        };
        row.validate_repo_gen(expected_gen)?;
        row.diff_request_for(file_index)
            .ok_or_else(|| tr("git-uncommitted-missing"))
    }

    /// Toggles one of the 4 filter dropdown popovers (`Branch`, `Author`, `Date`, `Path`).
    pub(crate) fn toggle_filter_dropdown(&mut self, target: GitLogFilterDropdown) {
        self.w9.filter_popover_query.clear();
        if self.w9.active_dropdown == target {
            self.w9.active_dropdown = GitLogFilterDropdown::None;
        } else {
            self.w9.active_dropdown = target;
        }
    }

    /// Closes any open filter dropdown popover and resets its draft query.
    pub(crate) fn close_filter_dropdown(&mut self) {
        self.w9.active_dropdown = GitLogFilterDropdown::None;
        self.w9.filter_popover_query.clear();
    }

    /// Returns recorded console entry count for wheel clamping.
    pub(crate) fn console_count(&self) -> usize {
        self.service.as_deref().map_or_else(
            || self.console.entries().len(),
            super::p9w4_helpers::console_entry_count,
        )
    }

    /// Applies a branch filter chosen from the Branch dropdown and reloads the graph.
    pub(crate) fn select_branch_dropdown(&mut self, branch: Option<String>) -> Result<(), String> {
        self.w9.active_dropdown = GitLogFilterDropdown::None;
        let mut filter = self.paginator.filter().clone();
        filter.branch = branch.filter(|s| !s.trim().is_empty());
        self.reset_paginator_filter(filter);
        self.refresh_page_only()
    }

    /// Applies an author filter chosen from the Author dropdown and reloads the graph.
    pub(crate) fn select_author_filter(&mut self, author: Option<String>) -> Result<(), String> {
        self.w9.active_dropdown = GitLogFilterDropdown::None;
        let mut filter = self.paginator.filter().clone();
        filter.author = author.filter(|s| !s.trim().is_empty());
        self.reset_paginator_filter(filter);
        self.refresh_page_only()
    }

    /// Applies a localized date preset from the Date dropdown and reloads the graph.
    pub(crate) fn select_date_preset(&mut self, preset: DatePreset) -> Result<(), String> {
        self.w9.active_dropdown = GitLogFilterDropdown::None;
        self.w9.active_date_preset = preset;
        let mut filter = self.paginator.filter().clone();
        filter.date_from = preset.to_date_from(current_epoch_secs());
        filter.date_to = None;
        self.reset_paginator_filter(filter);
        self.refresh_page_only()
    }

    /// Applies a path filter chosen from the Path dropdown and reloads the graph.
    pub(crate) fn select_path_filter(&mut self, path: Option<String>) -> Result<(), String> {
        self.w9.active_dropdown = GitLogFilterDropdown::None;
        let mut filter = self.paginator.filter().clone();
        filter.path = path.filter(|s| !s.trim().is_empty());
        self.reset_paginator_filter(filter);
        self.refresh_page_only()
    }

    /// Counts active filter dimensions on the current Git Log filter.
    pub(crate) fn active_filter_count(&self) -> usize {
        count_active_filters(self.active_filter())
    }

    /// Builds deduplicated candidates for all 4 interactive filter dropdowns.
    pub(super) fn build_filter_candidates(&self) -> FilterCandidates {
        let repo_folders = collect_repo_folders(&self.e4.workspace_root, &self.e4.discovered_repos);
        FilterCandidates::build_with_context(FilterCandidateContext {
            refs: &self.refs,
            commits: self.paginator.commits(),
            known_authors: &self.w9.known_authors,
            selected_details: self.selected_details.as_ref(),
            virtual_uncommitted: self.w9.virtual_uncommitted.as_ref(),
            known_paths: &self.w9.known_paths,
            repo_folders: &repo_folders,
            now_epoch_secs: current_epoch_secs(),
        })
    }

    /// Builds the active `RepoOpState` Continue/Abort banner model, if in a multi-step op.
    pub(crate) fn repo_op_banner(&self) -> Option<RepoOpBannerModel> {
        let conflicts = self
            .w9
            .virtual_uncommitted
            .as_ref()
            .map(VirtualUncommittedRow::conflict_paths)
            .unwrap_or_default();
        RepoOpBannerModel::from_repo_state(self.w9.repo_op_state, conflicts)
    }

    /// Opens the race-safe right-click context menu for one loaded commit handle.
    pub(crate) fn open_commit_menu(&mut self, handle: CommitHandle) -> Result<(), String> {
        if handle == VIRTUAL_UNCOMMITTED_HANDLE {
            return Err(tr("git-uncommitted-no-menu"));
        }
        let Some(commit) = self
            .paginator
            .commits()
            .iter()
            .find(|entry| entry.handle == handle)
        else {
            return Err(tr("git-commit-not-in-list"));
        };
        let oid = commit.oid.as_str().to_owned();
        let short_oid = commit.short_oid.clone();
        let subject = commit.subject.clone();
        let has_parent = !commit.parents.is_empty();
        let is_head = self.is_commit_head(handle);
        let has_child = self.find_child_commit_handle(handle).is_some();
        let can_undo = is_head && has_parent;
        let repo_root = self.commit_repo_root_for(handle);
        let repo_name = self.commit_repo_name_for(handle);
        self.w9.active_dropdown = GitLogFilterDropdown::None;
        self.w9.branch_menu = None;
        self.w9.commit_menu = Some(CommitContextMenuState {
            handle,
            oid,
            short_oid,
            subject,
            repo_gen: self.w9.repo_gen,
            is_head,
            has_parent,
            has_child,
            can_undo,
            can_edit_message: is_head,
            repo_name,
            repo_root,
        });
        Ok(())
    }

    /// Closes the commit context menu without altering repository state.
    pub(crate) fn close_commit_menu(&mut self) {
        self.w9.commit_menu = None;
    }

    /// Dispatches one typed `CommitMenuAction` against the commit's OWN owning repository.
    pub(crate) fn execute_commit_menu_action(
        &mut self,
        action: CommitMenuAction,
    ) -> Result<CommitMenuExecution, String> {
        let Some(menu) = self.w9.commit_menu.take() else {
            return Err(tr("git-menu-not-open"));
        };
        let repo_gen = self.w9.repo_gen;
        let target_root = if menu.repo_root.as_os_str().is_empty() {
            self.commit_repo_root_for(menu.handle)
        } else {
            menu.repo_root.clone()
        };
        if let Some(res) =
            self.try_execute_w25_menu_action(&menu, action, target_root.clone(), repo_gen)
        {
            return res;
        }
        let target_repo = self.open_target_repo_for(&target_root)?;
        let outcome = match plan_menu_action(&target_repo, &menu, action, repo_gen) {
            MenuActionPlan::Immediate(immediate) => immediate,
            MenuActionPlan::AsyncOp(plan) => {
                self.spawn_menu_op_in_repo(
                    target_root,
                    plan.args,
                    plan.label,
                    plan.success_notice,
                    plan.can_enter_conflict,
                    None,
                )?;
                CommitMenuExecution::Completed { notice: plan.pending_notice }
            }
        };
        if let CommitMenuExecution::NeedsDestructiveConfirm(guard) = &outcome {
            self.w9.destructive_guard = Some(guard.clone());
        }
        Ok(outcome)
    }

    fn open_target_repo_for(&mut self, target_root: &std::path::Path) -> Result<kode_git::GitCliRepo, String> {
        if let Some(active) = self.repo.as_ref()
            && active.worktree_dir() == target_root
        {
            return kode_git::GitCliRepo::open(target_root).map_err(|e| e.to_string());
        }
        if let Ok(repo) = kode_git::GitCliRepo::open(target_root) {
            return Ok(repo);
        }
        self.ensure_repo()?;
        let active_root = self
            .repo
            .as_ref()
            .ok_or_else(|| tr("git-repo-unavailable"))?
            .worktree_dir()
            .to_path_buf();
        kode_git::GitCliRepo::open(&active_root).map_err(|e| e.to_string())
    }

    /// Cancels a pending destructive `Reset --hard` confirmation dialog.
    pub(crate) fn cancel_destructive_reset(&mut self) {
        self.w9.destructive_guard = None;
    }

    /// Confirms and executes a guarded `git reset --hard` on the target commit's own sub-repo.
    pub(crate) fn confirm_destructive_reset(&mut self) -> Result<CommitMenuExecution, String> {
        let Some(mut guard) = self.w9.destructive_guard.take() else {
            return Err(tr("git-reset-none-pending"));
        };
        guard.confirmed = true;
        validate_reset_guard(&guard, self.w9.repo_gen)?;
        let target_root = if guard.repo_root.as_os_str().is_empty() {
            self.current_repo_root()
        } else {
            guard.repo_root.clone()
        };
        let target_repo = self.open_target_repo_for(&target_root)?;
        let backup_ref = create_pre_reset_backup_ref(&target_repo)?;
        let args = [
            ("short", ArgValue::Str(&guard.short_oid)),
            ("ref", ArgValue::Str(&backup_ref)),
        ];
        self.spawn_menu_op_in_repo(
            target_root,
            vec!["reset".to_owned(), "--hard".to_owned(), guard.target_oid.clone()],
            "git-reset-hard-label",
            tr_args("git-reset-hard-done", &args),
            false,
            Some(backup_ref.clone()),
        )?;
        Ok(CommitMenuExecution::Completed {
            notice: tr_args("git-reset-hard-bg", &args),
        })
    }

    /// Continues the active multi-step Git operation (`merge`/`rebase`/`cherry-pick`/`revert`).
    pub(crate) fn continue_repo_op(&mut self) -> Result<String, String> {
        let repo_gen = self.w9.repo_gen;
        self.ensure_repo()?;
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| tr("git-repo-unavailable"))?;
        let Some(plan) = plan_continue_repo_op(repo, repo_gen)? else {
            return Ok(tr("git-no-conflict-op"));
        };
        self.spawn_menu_op(
            plan.args,
            plan.label,
            plan.success_notice,
            plan.can_enter_conflict,
            None,
        )?;
        Ok(plan.pending_notice)
    }

    /// Aborts the active multi-step Git operation and refreshes the repository snapshot.
    pub(crate) fn abort_repo_op(&mut self) -> Result<String, String> {
        self.ensure_repo()?;
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| tr("git-repo-unavailable"))?;
        let Some(plan) = plan_abort_repo_op(repo)? else {
            return Ok(tr("git-no-conflict-op"));
        };
        self.spawn_menu_op(
            plan.args,
            plan.label,
            plan.success_notice,
            plan.can_enter_conflict,
            None,
        )?;
        Ok(plan.pending_notice)
    }

    /// Resets Wave 9 dropdown/selection state when `clear_filters()` is invoked.
    pub(super) fn reset_w9_filters(&mut self) {
        self.w9.active_dropdown = GitLogFilterDropdown::None;
        self.w9.active_date_preset = DatePreset::All;
        self.w9.filter_popover_query.clear();
        self.w9.virtual_row_selected = false;
    }

    /// Resets filter state to defaults and refreshes the graph.
    pub(super) fn clear_all_filters_inner(&mut self) -> Result<(), String> {
        self.reset_w9_filters();
        self.reset_paginator_filter(GitLogFilter::default());
        self.refresh_page_only()
    }

    /// Returns the shared repository service handle when attached.
    #[cfg(test)]
    pub(crate) const fn service(&self) -> Option<&std::sync::Arc<kode_git::SharedGitService>> {
        self.service.as_ref()
    }
}
