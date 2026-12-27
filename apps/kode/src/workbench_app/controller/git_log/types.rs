// @author kongweiguang

//! Read-only view projection structs passed from `GitLogController` to Diff and Git Log emitters.

use kode_git::{
    CommitDetails, CommitFileTreeNode, CommitHandle, DiffViewLayout, GitConsoleEntry, GitLogCommit,
    GitLogFilter, GitRefEntry, GraphEdgeKey, GraphRowLayout, RepoOpState,
};

use super::context_menu::{CommitContextMenuState, DestructiveResetGuard, RepoOpBannerModel};
use super::filters::{FilterCandidates, GitLogFilterDropdown};
use super::lane_navigation::LogPlacement;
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
        reason = "Read by Wave 9 Integration Owner when wiring stale-snapshot UI indicators."
    )]
    pub(crate) repo_gen: u64,
    pub(crate) virtual_uncommitted: Option<VirtualUncommittedRow>,
    pub(crate) virtual_row_selected: bool,
    pub(crate) active_dropdown: GitLogFilterDropdown,
    pub(crate) active_filter_count: usize,
    pub(crate) filter_candidates: FilterCandidates,
    #[allow(
        dead_code,
        reason = "Read by Wave 9 Integration Owner when wiring RepoOpState badges."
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
}
