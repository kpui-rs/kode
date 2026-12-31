// @author kongweiguang

//! Read-only view projection structs passed from `GitLogController` to Diff and Git Log emitters.

use kode_git::{
    CommitDetails, CommitFileTreeNode, CommitHandle, DiffViewLayout, GitConsoleEntry, GitLogCommit,
    GitLogFilter, GitRefEntry, GraphEdgeKey, GraphRowLayout, RepoOpState,
};

use super::context_menu::{CommitContextMenuState, DestructiveResetGuard, RepoOpBannerModel};
use super::filters::{DatePreset, FilterCandidates, GitLogFilterDropdown};
use super::lane_navigation::{GitDetailsTab, LogPlacement};
use super::virtual_row::VirtualUncommittedRow;

/// Projection bundle passed to the Diff viewer emitter without exposing mutable internals.
#[derive(Clone, Debug)]
pub(crate) struct DiffViewData {
    pub(crate) path: String,
    pub(crate) left_badge: String,
    pub(crate) right_badge: String,
    pub(crate) left_header: String,
    pub(crate) right_header: String,
    pub(crate) layout: DiffViewLayout,
    pub(crate) ignore_whitespace: bool,
    pub(crate) allows_stage: bool,
    pub(crate) allows_revert: bool,
    pub(crate) is_commit_diff: bool,
    pub(crate) added_lines: u64,
    pub(crate) removed_lines: u64,
    pub(crate) hunk_count: usize,
    pub(crate) active_hunk: usize,
    pub(crate) file_index: usize,
    pub(crate) file_count: usize,
    pub(crate) scroll_row: usize,
    pub(crate) scroll_col: usize,
    pub(crate) word_wrap: bool,
    pub(crate) total_rows: usize,
    pub(crate) summary_notice: Option<String>,
    pub(crate) rows: Vec<kode_git::DiffViewRow>,
    pub(crate) connectors: Vec<kode_git::DiffConnectorBand>,
    pub(crate) left_image_bytes: Option<Vec<u8>>,
    pub(crate) right_image_bytes: Option<Vec<u8>>,
    pub(crate) conflict_base_text: Option<String>,
    pub(crate) conflict_current_text: Option<String>,
    pub(crate) conflict_incoming_text: Option<String>,
    pub(crate) merge_session: Option<super::dd14_state::MergeSessionState>,
    pub(crate) selected_lines: std::collections::BTreeSet<kode_git::StageLine>,
    pub(crate) selected_line_count: usize,
    pub(crate) can_stage_lines: bool,
    pub(crate) can_unstage_lines: bool,
    pub(crate) can_revert_lines: bool,
}

/// Projection bundle passed to the 3-pane bottom Git Log and Console emitter.
#[derive(Clone, Debug)]
pub(crate) struct GitLogViewData {
    pub(crate) available: bool,
    pub(crate) loading: bool,
    pub(crate) refs: Vec<GitRefEntry>,
    pub(crate) filter: GitLogFilter,
    pub(crate) commits: Vec<GitLogCommit>,
    pub(crate) graph_rows: Vec<GraphRowLayout>,
    #[allow(dead_code, reason = "Retained pagination flag for footer/status queries")]
    pub(crate) has_more: bool,
    pub(crate) max_lanes: usize,
    pub(crate) graph_scroll_offset: usize,
    pub(crate) details_scroll_offset: usize,
    pub(crate) selected_handle: Option<CommitHandle>,
    pub(crate) selected_details: Option<CommitDetails>,
    pub(crate) tree_mode: bool,
    pub(crate) file_nodes: Vec<CommitFileTreeNode>,
    pub(crate) console_entries: Vec<GitConsoleEntry>,
    #[allow(
        dead_code,
        reason = "Monotonic snapshot generation field checked by Git Log staleness guards."
    )]
    pub(crate) repo_gen: u64,
    pub(crate) virtual_uncommitted: Option<VirtualUncommittedRow>,
    pub(crate) virtual_row_selected: bool,
    pub(crate) active_dropdown: GitLogFilterDropdown,
    pub(crate) active_date_preset: DatePreset,
    pub(crate) active_filter_count: usize,
    pub(crate) filter_popover_query: String,
    pub(crate) filter_candidates: FilterCandidates,
    pub(crate) last_error: Option<String>,
    #[allow(
        dead_code,
        reason = "Tracked repository operation state paired with repo_op_banner."
    )]
    pub(crate) repo_op_state: RepoOpState,
    pub(crate) repo_op_banner: Option<RepoOpBannerModel>,
    pub(crate) commit_menu: Option<CommitContextMenuState>,
    pub(crate) destructive_guard: Option<DestructiveResetGuard>,
    #[allow(
        dead_code,
        reason = "Read when emitting ToEditor/ToPanel placement toggle"
    )]
    pub(crate) placement: LogPlacement,
    #[allow(
        dead_code,
        reason = "Read when highlighting hovered Bezier edges in canvas_graph"
    )]
    pub(crate) hovered_edge: Option<GraphEdgeKey>,
    pub(crate) overflow_ref_popover: Option<(CommitHandle, Vec<String>)>,
    pub(crate) head_branch: Option<String>,
    pub(crate) loading_more: bool,
    pub(crate) load_more_failed: bool,
    pub(crate) collapsed_ref_groups: u8,
    #[allow(dead_code, reason = "Retained for backward compatibility with details tab tests")]
    pub(crate) details_tab: GitDetailsTab,
    pub(crate) group_by_repo: bool,
    pub(crate) origin_collapsed: bool,
    pub(crate) expanded_log_repos: std::collections::BTreeSet<usize>,
    pub(crate) repo_name: String,
    pub(crate) commit_repo_names: std::collections::HashMap<CommitHandle, String>,
    pub(crate) all_repo_names: Vec<String>,
    pub(crate) selected_repo_section: Option<(usize, kode_git::GitRefKind)>,
    pub(crate) tag_prompt: Option<crate::workbench_app::emit::bottom::git_log::log_models::TagPromptState>,
    pub(crate) favorites_only: bool,
    pub(crate) sort_order: crate::workbench_app::emit::bottom::git_log::log_models::GitLogSortOrder,
    pub(crate) branch_menu: Option<crate::workbench_app::emit::bottom::git_log::log_models::BranchMenuState>,
    pub(crate) branch_delete_confirm: Option<crate::workbench_app::emit::bottom::git_log::log_models::BranchDeleteConfirmState>,
    pub(crate) console_tab_hidden: bool,
    pub(crate) selected_ref_index: Option<usize>,
    pub(crate) reset_modal: Option<crate::workbench_app::emit::bottom::git_log::log_models::ResetBranchModalState>,
    pub(crate) reword_prompt: Option<crate::workbench_app::emit::bottom::git_log::log_models::RewordPromptState>,
    pub(crate) stash_modal: Option<crate::workbench_app::emit::bottom::git_log::log_models::StashModalState>,
}

impl GitLogViewData {
    /// Returns an empty placeholder used when a hidden/inactive dock skips Git Log projection.
    pub(crate) fn empty() -> Self {
        Self {
            available: false,
            loading: false,
            refs: Vec::new(),
            filter: GitLogFilter::default(),
            commits: Vec::new(),
            graph_rows: Vec::new(),
            has_more: false,
            max_lanes: 0,
            graph_scroll_offset: 0,
            details_scroll_offset: 0,
            selected_handle: None,
            selected_details: None,
            tree_mode: true,
            file_nodes: Vec::new(),
            console_entries: Vec::new(),
            repo_gen: 0,
            virtual_uncommitted: None,
            virtual_row_selected: false,
            active_dropdown: GitLogFilterDropdown::None,
            active_date_preset: DatePreset::All,
            active_filter_count: 0,
            filter_popover_query: String::new(),
            filter_candidates: FilterCandidates::default(),
            last_error: None,
            repo_op_state: RepoOpState::Normal,
            repo_op_banner: None,
            commit_menu: None,
            destructive_guard: None,
            placement: LogPlacement::BottomPanel,
            hovered_edge: None,
            overflow_ref_popover: None,
            head_branch: None,
            loading_more: false,
            load_more_failed: false,
            collapsed_ref_groups: 0,
            details_tab: GitDetailsTab::Details,
            group_by_repo: true,
            origin_collapsed: false,
            expanded_log_repos: std::collections::BTreeSet::new(),
            repo_name: String::new(),
            commit_repo_names: std::collections::HashMap::new(),
            all_repo_names: Vec::new(),
            selected_repo_section: None,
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

impl super::GitLogController {
    /// Returns monotonic version components `(repo_gen, filter_and_console_gen, diff_seq)` for cache fencing.
    ///
    /// `console_gen` is folded into element `.1` (not `.0` or `.2`) so console appends/clears
    /// invalidate `BottomPanelVersion` immediately without busting `repo_gen` caches or churning
    /// `EditorAreaVersion` / `StatusVersion`.
    pub(crate) const fn version_stamp(&self) -> (u64, u64, u64) {
        let filter_and_console = self
            .filter_generation
            .wrapping_add(self.async_git.console_gen.rotate_left(32));
        (self.w9.repo_gen, filter_and_console, self.diff_snapshot_seq)
    }

    /// Returns whether any Git Log popup or dropdown overlay is currently open.
    pub(crate) fn has_active_popup(&self) -> bool {
        self.w9.active_dropdown != GitLogFilterDropdown::None
            || self.w9.commit_menu.is_some()
            || self.w9.destructive_guard.is_some()
            || self.w9.tag_prompt.is_some()
            || self.w9.branch_menu.is_some()
            || self.w9.branch_delete_confirm.is_some()
            || self.w9.reset_modal.is_some()
            || self.w9.reword_prompt.is_some()
            || self.w9.stash_modal.is_some()
            || self.e4.overflow_ref_popover.is_some()
    }

    /// Returns a compact hash over all Git Log overlay state so `REGION_OVERLAY` invalidates on change.
    pub(crate) fn overlay_impact_hash(&self) -> u64 {
        fn mix(h: u64, v: u64) -> u64 {
            h.rotate_left(7) ^ v.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        }
        fn mix_bytes(mut h: u64, bytes: &[u8]) -> u64 {
            for &b in bytes {
                h = h.wrapping_mul(1_099_511_628_211) ^ u64::from(b);
            }
            h
        }
        let mut h = mix(0, self.w9.active_dropdown.raw());
        h = mix_bytes(h, self.filter_popover_query().as_bytes());
        h = mix(h, u64::from(self.w9.commit_menu.is_some()));
        if let Some(m) = self.w9.commit_menu.as_ref() {
            h = mix(mix(h, m.handle.raw()), m.repo_gen);
            h = mix_bytes(h, m.oid.as_bytes());
        }
        h = mix(h, u64::from(self.w9.reset_modal.is_some()));
        if let Some(m) = self.w9.reset_modal.as_ref() {
            h = mix(mix(h, m.mode.raw()), m.repo_gen);
            h = mix_bytes(h, m.target_oid.as_bytes());
        }
        h = mix(h, u64::from(self.w9.destructive_guard.is_some()));
        if let Some(g) = self.w9.destructive_guard.as_ref() {
            h = mix_bytes(mix(h, g.repo_gen), g.target_oid.as_bytes());
        }
        h = mix(h, u64::from(self.w9.branch_menu.is_some()));
        if let Some(bm) = self.w9.branch_menu.as_ref() {
            h = mix_bytes(mix(h, bm.ref_index as u64), bm.name.as_bytes());
        }
        h = mix(h, u64::from(self.w9.branch_delete_confirm.is_some()));
        if let Some(dc) = self.w9.branch_delete_confirm.as_ref() {
            h = mix_bytes(h, dc.name.as_bytes());
        }
        h = mix(h, u64::from(self.w9.tag_prompt.is_some()));
        if let Some(tp) = self.w9.tag_prompt.as_ref() {
            h = mix_bytes(h, tp.input.as_bytes());
            if let Some(err) = tp.error.as_deref() {
                h = mix_bytes(h, err.as_bytes());
            }
        }
        h = mix(h, u64::from(self.w9.reword_prompt.is_some()));
        if let Some(rp) = self.w9.reword_prompt.as_ref() {
            h = mix_bytes(h, rp.input.as_bytes());
            if let Some(err) = rp.error.as_deref() {
                h = mix_bytes(h, err.as_bytes());
            }
        }
        h = mix(h, u64::from(self.w9.stash_modal.is_some()));
        if let Some(sm) = self.w9.stash_modal.as_ref() {
            h = hash_stash_modal(h, sm);
        }
        mix(h, u64::from(self.e4.overflow_ref_popover.is_some()))
    }
}

fn hash_stash_modal(
    mut h: u64,
    sm: &crate::workbench_app::emit::bottom::git_log::log_models::StashModalState,
) -> u64 {
    use crate::workbench_app::emit::bottom::git_log::log_models::StashDialogMode;
    fn mix(h: u64, v: u64) -> u64 {
        h.rotate_left(7) ^ v.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
    fn mix_bytes(mut h: u64, bytes: &[u8]) -> u64 {
        for &b in bytes {
            h = h.wrapping_mul(1_099_511_628_211) ^ u64::from(b);
        }
        h
    }
    h = mix_bytes(h, sm.repo_root.to_string_lossy().as_bytes());
    match &sm.mode {
        StashDialogMode::Push {
            message,
            include_untracked,
            error,
        } => {
            h = mix_bytes(mix(h, 1), message.as_bytes());
            h = mix(h, u64::from(*include_untracked));
            if let Some(err) = error.as_deref() {
                h = mix_bytes(h, err.as_bytes());
            }
        }
        StashDialogMode::Unstash {
            entries,
            selected_index,
            error,
            preview,
            preview_req_gen,
            confirm_drop_selector,
        } => {
            h = mix(mix(mix(h, 2), entries.len() as u64), *selected_index as u64);
            h = mix(h, *preview_req_gen);
            for entry in entries {
                h = mix(mix_bytes(h, entry.selector.as_bytes()), entry.file_count as u64);
            }
            if let Some(sel) = confirm_drop_selector.as_deref() {
                h = mix_bytes(mix(h, 1), sel.as_bytes());
            }
            if let Some(err) = error.as_deref() {
                h = mix_bytes(h, err.as_bytes());
            }
            h = hash_stash_preview(h, preview);
        }
    }
    h
}

fn hash_stash_preview(
    mut h: u64,
    preview: &crate::workbench_app::emit::bottom::git_log::log_models::StashPreviewState,
) -> u64 {
    use crate::workbench_app::emit::bottom::git_log::log_models::StashPreviewState;
    fn mix(h: u64, v: u64) -> u64 {
        h.rotate_left(7) ^ v.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
    fn mix_bytes(mut h: u64, bytes: &[u8]) -> u64 {
        for &b in bytes {
            h = h.wrapping_mul(1_099_511_628_211) ^ u64::from(b);
        }
        h
    }
    match preview {
        StashPreviewState::Idle => mix(h, 10),
        StashPreviewState::Loading { selector } => mix_bytes(mix(h, 11), selector.as_bytes()),
        StashPreviewState::Loaded {
            selector,
            files,
            total_added,
            total_deleted,
            snippet_lines,
            truncated_files,
        } => {
            h = mix_bytes(mix(h, 12), selector.as_bytes());
            h = mix(mix(h, files.len() as u64), *total_added as u64);
            h = mix(mix(h, *total_deleted as u64), *truncated_files as u64);
            for f in files {
                h = mix(
                    mix_bytes(h, f.path.as_bytes()),
                    (f.added as u64) ^ ((f.deleted as u64) << 16),
                );
            }
            mix(h, snippet_lines.len() as u64)
        }
        StashPreviewState::Failed { selector, message } => {
            mix_bytes(mix_bytes(mix(h, 13), selector.as_bytes()), message.as_bytes())
        }
    }
}
