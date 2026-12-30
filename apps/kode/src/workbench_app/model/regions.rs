// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "D5 defines the seven read-only regional views consumed directly by D6"
)]

//! Pure read-only regional view snapshots for the seven independent workbench regions.
//!
//! Splits the monolithic `WorkbenchView` into seven independent regions so D5/D6 can build,
//! compare, and eventually mount each workbench area without touching inactive panels.

use std::collections::BTreeMap;
use std::sync::Arc;

use kode_core::RecentWorkspaceEntry;
use kode_git::{BranchList, ChangeTreeEntry, FolderStateSummary, RepoOpState};

use super::region_versions::{
    BottomPanelVersion, EditorAreaVersion, LeftPanelVersion, OverlayVersion, RegionVersions,
    RightPanelVersion, StatusVersion, TopbarVersion,
};
use super::{
    CloseView, DiagnosticCounts, EditorLineView, OutlineRow, SearchView, StickyHeaderView, TabView,
};
use crate::explorer::ExplorerRow;
use crate::workbench_app::controller::{
    CommittedPaneHeights, DiffViewData, GitLogViewData, SecondaryPaneView,
};
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::preview::PreviewSnapshot;
use crate::workbench_app::shell_state::{DrawerMode, PanelId};
use crate::workbench_app::terminal::{TerminalScreenView, TerminalSelection};

/// Projection payload for a tool relocated across Left, Right, or Bottom docks.
#[derive(Clone, Debug)]
pub(crate) enum DockedToolView {
    Explorer {
        rows: Arc<[ExplorerRow]>,
        total_rows: usize,
        scroll_offset: usize,
        intra_row_offset_px: f32,
    },
    Commit {
        entries: Arc<[ChangeTreeEntry]>,
        folders: Arc<BTreeMap<String, FolderStateSummary>>,
    },
    Search(SearchView),
    Outline {
        rows: Arc<[OutlineRow]>,
        total: usize,
    },
    Terminal {
        screen: Arc<TerminalScreenView>,
        selection: Option<TerminalSelection>,
    },
    GitLog(Arc<GitLogViewData>),
    Problems {
        diagnostics: DiagnosticCounts,
        project_diagnostics: DiagnosticCounts,
        current: Arc<[ProblemItemView]>,
        project: Arc<[ProblemItemView]>,
    },
}

/// Read-only projection for the compact topbar region.
#[derive(Clone, Debug)]
pub(crate) struct TopbarView {
    pub(crate) title: String,
    pub(crate) branch: String,
    pub(crate) branches: Arc<BranchList>,
    pub(crate) repo_op_state: RepoOpState,
    pub(crate) version: TopbarVersion,
}

/// Read-only projection for the left dock region.
#[derive(Clone, Debug)]
pub(crate) struct LeftPanelView {
    pub(crate) visible: bool,
    pub(crate) active_panel: PanelId,
    pub(crate) explorer_rows: Arc<[ExplorerRow]>,
    pub(crate) explorer_total_rows: usize,
    pub(crate) explorer_scroll_offset: usize,
    pub(crate) explorer_intra_row_offset_px: f32,
    pub(crate) commit_entries: Arc<[ChangeTreeEntry]>,
    pub(crate) commit_folders: Arc<BTreeMap<String, FolderStateSummary>>,
    pub(crate) has_commit_changes: bool,
    pub(crate) search: Option<SearchView>,
    pub(crate) outline: Arc<[OutlineRow]>,
    pub(crate) outline_total: usize,
    pub(crate) dock_tool: Option<DockedToolView>,
    pub(crate) version: LeftPanelVersion,
}

/// Read-only projection for the center editor, tabs, preview, diff, and split region.
#[derive(Clone, Debug)]
pub(crate) struct EditorAreaView {
    pub(crate) tabs: Arc<[TabView]>,
    pub(crate) active_path: String,
    pub(crate) has_active_document: bool,
    pub(crate) editor_lines: Arc<[EditorLineView]>,
    pub(crate) sticky_headers: Arc<[StickyHeaderView]>,
    pub(crate) editor_total_lines: u64,
    pub(crate) editor_display_rows: u64,
    pub(crate) folding: Arc<kode_editor::FoldingMap>,
    pub(crate) editor_error: Option<String>,
    pub(crate) editor_scroll_line: u64,
    pub(crate) editor_scroll_col: usize,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
    pub(crate) editor_selection: Option<(u64, u64)>,
    pub(crate) editor_bracket_pair: Option<(u64, u64)>,
    pub(crate) editor_find_matches: Vec<(u64, u64)>,
    pub(crate) editor_active_find: Option<(u64, u64)>,
    pub(crate) preview_label: &'static str,
    pub(crate) preview_tab_label: Option<String>,
    pub(crate) preview_snapshot: Option<PreviewSnapshot>,
    pub(crate) diff: Option<Arc<DiffViewData>>,
    pub(crate) diff_toolbar: bool,
    pub(crate) split_secondary: Option<SecondaryPaneView>,
    pub(crate) recent_workspaces: Arc<[RecentWorkspaceEntry]>,
    pub(crate) workspace_root: String,
    pub(crate) pane_heights: CommittedPaneHeights,
    pub(crate) version: EditorAreaVersion,
}

/// Read-only projection for the bottom drawer region.
#[derive(Clone, Debug)]
pub(crate) struct BottomPanelView {
    pub(crate) drawer: DrawerMode,
    pub(crate) active_panel: PanelId,
    pub(crate) terminal: Option<Arc<TerminalScreenView>>,
    pub(crate) terminal_selection: Option<TerminalSelection>,
    pub(crate) git_log: Option<Arc<GitLogViewData>>,
    pub(crate) diagnostics: DiagnosticCounts,
    pub(crate) project_diagnostics: DiagnosticCounts,
    pub(crate) problems_current: Arc<[ProblemItemView]>,
    pub(crate) problems_project: Arc<[ProblemItemView]>,
    pub(crate) search: Option<SearchView>,
    pub(crate) commit_entries: Arc<[ChangeTreeEntry]>,
    pub(crate) commit_folders: Arc<BTreeMap<String, FolderStateSummary>>,
    pub(crate) dock_tool: Option<DockedToolView>,
    pub(crate) pane_heights: CommittedPaneHeights,
    pub(crate) version: BottomPanelVersion,
}

/// Read-only projection for the right dock region.
#[derive(Clone, Debug)]
pub(crate) struct RightPanelView {
    pub(crate) visible: bool,
    pub(crate) active_panel: PanelId,
    pub(crate) outline: Arc<[OutlineRow]>,
    pub(crate) outline_total: usize,
    pub(crate) preview_label: &'static str,
    pub(crate) preview_tab_label: Option<String>,
    pub(crate) preview_snapshot: Option<PreviewSnapshot>,
    pub(crate) has_commit_changes: bool,
    pub(crate) dock_tool: Option<DockedToolView>,
    pub(crate) version: RightPanelVersion,
}

/// Read-only projection for the bottom status bar region.
#[derive(Clone, Debug)]
pub(crate) struct StatusView {
    pub(crate) active_path: String,
    pub(crate) breadcrumb: String,
    pub(crate) diff_path: Option<String>,
    pub(crate) has_active_document: bool,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
    pub(crate) selected_chars: usize,
    pub(crate) encoding: &'static str,
    pub(crate) eol: &'static str,
    pub(crate) language: &'static str,
    pub(crate) vim_badge: Option<&'static str>,
    pub(crate) vim_pending: String,
    pub(crate) vim_ex_line: Option<String>,
    pub(crate) diagnostics: DiagnosticCounts,
    /// Enclosing symbol chain (`0..=2` rows) derived from the cached local Outline index.
    pub(crate) outline: Vec<OutlineRow>,
    pub(crate) service_error: Option<String>,
    pub(crate) version: StatusVersion,
}

/// Read-only projection for overlays, popups, switchers, and close confirmation.
#[derive(Clone, Debug)]
pub(crate) struct OverlayView {
    pub(crate) title: String,
    pub(crate) branch: String,
    pub(crate) workspace_root: String,
    pub(crate) branches: Arc<BranchList>,
    pub(crate) repo_op_state: RepoOpState,
    pub(crate) recent_workspaces: Arc<[RecentWorkspaceEntry]>,
    pub(crate) close: Option<CloseView>,
    pub(crate) search: Option<SearchView>,
    pub(crate) git_log: Option<Arc<GitLogViewData>>,
    pub(crate) tabs: Arc<[TabView]>,
    pub(crate) commit_entries: Arc<[ChangeTreeEntry]>,
    pub(crate) editor_total_lines: u64,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
    pub(crate) folding: Option<Arc<kode_editor::FoldingMap>>,
    pub(crate) version: OverlayVersion,
}

/// All seven independent regional views paired with their monotonic version stamps.
#[derive(Clone, Debug)]
pub(crate) struct RegionalViews {
    pub(crate) topbar: TopbarView,
    pub(crate) left: LeftPanelView,
    pub(crate) editor: EditorAreaView,
    pub(crate) bottom: BottomPanelView,
    pub(crate) right: RightPanelView,
    pub(crate) status: StatusView,
    pub(crate) overlay: OverlayView,
    pub(crate) versions: RegionVersions,
}

impl RegionalViews {
    /// Returns the combined region version stamp bundle for dirty checking.
    #[must_use]
    pub(crate) const fn versions(&self) -> &RegionVersions {
        &self.versions
    }
}

/// Returns an empty `SearchView` placeholder for inactive docks without allocating hits.
pub(crate) fn empty_search_view() -> SearchView {
    SearchView {
        state: crate::search_panel::SearchPanelState::Closed,
        hits: Vec::new(),
        total_hits: 0,
        files_scanned: 0,
        truncated: false,
    }
}
