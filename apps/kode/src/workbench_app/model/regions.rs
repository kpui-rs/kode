// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "D5 defines the seven read-only regional views consumed directly by D6"
)]

//! Pure read-only regional view snapshots and `WorkbenchView::from_regions`.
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
    WorkbenchView,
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

impl WorkbenchView {
    /// Reassembles a compatibility `WorkbenchView` from `RegionalViews` sharing all `Arc` handles.
    #[allow(
        clippy::too_many_lines,
        reason = "Reassembles compatibility WorkbenchView from seven regional snapshots"
    )]
    pub(crate) fn from_regions(regions: &RegionalViews) -> Self {
        let docked = [
            regions.left.dock_tool.as_ref(),
            regions.right.dock_tool.as_ref(),
            regions.bottom.dock_tool.as_ref(),
        ];
        let (explorer_rows, explorer_total_rows, explorer_scroll_offset, explorer_intra_row_offset_px) =
            resolve_explorer(regions, &docked);
        let (outline, outline_total) = resolve_outline(regions, &docked);
        let commit_entries = resolve_commit_entries(regions, &docked);
        let commit_folders = resolve_commit_folders(regions, &docked);
        let terminal = regions
            .bottom
            .terminal
            .as_deref()
            .cloned()
            .or_else(|| {
                docked.iter().copied().flatten().find_map(|t| match t {
                    DockedToolView::Terminal { screen, .. } => Some((**screen).clone()),
                    _ => None,
                })
            })
            .unwrap_or_default();
        let search = regions
            .left
            .search
            .clone()
            .or_else(|| regions.bottom.search.clone())
            .or_else(|| regions.overlay.search.clone())
            .or_else(|| {
                docked.iter().copied().flatten().find_map(|t| match t {
                    DockedToolView::Search(s) => Some(s.clone()),
                    _ => None,
                })
            })
            .unwrap_or_else(empty_search_view);
        let git_log = regions
            .bottom
            .git_log
            .as_deref()
            .cloned()
            .or_else(|| regions.overlay.git_log.as_deref().cloned())
            .or_else(|| {
                docked.iter().copied().flatten().find_map(|t| match t {
                    DockedToolView::GitLog(g) => Some((**g).clone()),
                    _ => None,
                })
            })
            .unwrap_or_else(GitLogViewData::empty);
        let (project_diagnostics, problems_current, problems_project) =
            resolve_problems(regions, &docked);
        Self {
            title: regions.topbar.title.clone(),
            explorer_rows,
            explorer_total_rows,
            explorer_scroll_offset,
            explorer_intra_row_offset_px,
            editor_lines: regions.editor.editor_lines.to_vec(),
            sticky_headers: regions.editor.sticky_headers.to_vec(),
            editor_total_lines: regions.editor.editor_total_lines,
            editor_display_rows: regions.editor.editor_display_rows,
            folding: (*regions.editor.folding).clone(),
            editor_error: regions.editor.editor_error.clone(),
            #[cfg(test)]
            editor_scroll_line: regions.editor.editor_scroll_line,
            editor_scroll_col: regions.editor.editor_scroll_col,
            tabs: regions.editor.tabs.to_vec(),
            active_path: regions.editor.active_path.clone(),
            breadcrumb: regions.status.breadcrumb.clone(),
            has_active_document: regions.editor.has_active_document,
            branch: regions.topbar.branch.clone(),
            #[cfg(test)]
            changes: commit_entries.len(),
            cursor_line: regions.editor.cursor_line,
            cursor_column: regions.editor.cursor_column,
            selected_chars: regions.status.selected_chars,
            encoding: regions.status.encoding,
            eol: regions.status.eol,
            language: regions.status.language,
            vim_badge: regions.status.vim_badge,
            vim_pending: regions.status.vim_pending.clone(),
            vim_ex_line: regions.status.vim_ex_line.clone(),
            preview_label: regions.editor.preview_label,
            preview_tab_label: regions.editor.preview_tab_label.clone(),
            preview_snapshot: regions.editor.preview_snapshot.clone(),
            terminal,
            search,
            outline,
            outline_total,
            commit_entries,
            commit_folders,
            branches: Arc::clone(&regions.topbar.branches),
            repo_op_state: regions.topbar.repo_op_state,
            diagnostics: regions.status.diagnostics,
            project_diagnostics,
            problems_current,
            problems_project,
            close: regions.overlay.close.clone(),
            diff: regions.editor.diff.as_deref().cloned(),
            git_log,
            pane_heights: regions.editor.pane_heights,
        }
    }
}

fn resolve_explorer(
    regions: &RegionalViews,
    docked: &[Option<&DockedToolView>; 3],
) -> (Vec<ExplorerRow>, usize, usize, f32) {
    if !regions.left.explorer_rows.is_empty() || regions.left.explorer_total_rows > 0 {
        return (
            regions.left.explorer_rows.to_vec(),
            regions.left.explorer_total_rows,
            regions.left.explorer_scroll_offset,
            regions.left.explorer_intra_row_offset_px,
        );
    }
    if let Some(DockedToolView::Explorer {
        rows,
        total_rows,
        scroll_offset,
        intra_row_offset_px,
    }) = docked.iter().copied().flatten().find(|t| matches!(t, DockedToolView::Explorer { .. }))
    {
        return (rows.to_vec(), *total_rows, *scroll_offset, *intra_row_offset_px);
    }
    (Vec::new(), 0, 0, 0.0)
}

fn resolve_outline(
    regions: &RegionalViews,
    docked: &[Option<&DockedToolView>; 3],
) -> (Vec<OutlineRow>, usize) {
    if !regions.right.outline.is_empty() || regions.right.outline_total > 0 {
        return (regions.right.outline.to_vec(), regions.right.outline_total);
    }
    if !regions.left.outline.is_empty() || regions.left.outline_total > 0 {
        return (regions.left.outline.to_vec(), regions.left.outline_total);
    }
    if let Some(DockedToolView::Outline { rows, total }) = docked.iter().copied().flatten().find(|t| matches!(t, DockedToolView::Outline { .. })) {
        return (rows.to_vec(), *total);
    }
    (Vec::new(), 0)
}

fn resolve_commit_entries(
    regions: &RegionalViews,
    docked: &[Option<&DockedToolView>; 3],
) -> Arc<[ChangeTreeEntry]> {
    if !regions.left.commit_entries.is_empty() {
        return Arc::clone(&regions.left.commit_entries);
    }
    if !regions.bottom.commit_entries.is_empty() {
        return Arc::clone(&regions.bottom.commit_entries);
    }
    if !regions.overlay.commit_entries.is_empty() {
        return Arc::clone(&regions.overlay.commit_entries);
    }
    if let Some(DockedToolView::Commit { entries, .. }) = docked.iter().copied().flatten().find(|t| matches!(t, DockedToolView::Commit { .. })) {
        return Arc::clone(entries);
    }
    Arc::clone(&regions.left.commit_entries)
}

fn resolve_commit_folders(
    regions: &RegionalViews,
    docked: &[Option<&DockedToolView>; 3],
) -> Arc<BTreeMap<String, FolderStateSummary>> {
    if !regions.left.commit_folders.is_empty() {
        return Arc::clone(&regions.left.commit_folders);
    }
    if !regions.bottom.commit_folders.is_empty() {
        return Arc::clone(&regions.bottom.commit_folders);
    }
    if let Some(DockedToolView::Commit { folders, .. }) = docked.iter().copied().flatten().find(|t| matches!(t, DockedToolView::Commit { .. })) {
        return Arc::clone(folders);
    }
    Arc::clone(&regions.left.commit_folders)
}

fn resolve_problems(
    regions: &RegionalViews,
    docked: &[Option<&DockedToolView>; 3],
) -> (DiagnosticCounts, Vec<ProblemItemView>, Vec<ProblemItemView>) {
    if !regions.bottom.problems_current.is_empty()
        || !regions.bottom.problems_project.is_empty()
        || regions.bottom.project_diagnostics != DiagnosticCounts::default()
    {
        return (
            regions.bottom.project_diagnostics,
            regions.bottom.problems_current.to_vec(),
            regions.bottom.problems_project.to_vec(),
        );
    }
    if let Some(DockedToolView::Problems {
        project_diagnostics,
        current,
        project,
        ..
    }) = docked.iter().copied().flatten().find(|t| matches!(t, DockedToolView::Problems { .. }))
    {
        return (*project_diagnostics, current.to_vec(), project.to_vec());
    }
    (regions.bottom.project_diagnostics, Vec::new(), Vec::new())
}
