// @author kongweiguang
#![deny(unsafe_code)]

//! Thin single-region adapters constructing `WorkbenchView` strictly from one D5 regional view.
//!
//! Leaf emitters under `workbench_app::emit::*` read `context.view`. Rather than rewriting all 45+
//! leaf files in D6, each region constructs a zero-unrelated-work adapter populated exclusively
//! from its own D5 regional snapshot.

use std::collections::BTreeMap;
use std::sync::Arc;

use kode_git::{BranchList, RepoOpState};

use super::regions::{
    BottomPanelView, DockedToolView, EditorAreaView, LeftPanelView, OverlayView, RightPanelView,
    StatusView, TopbarView, empty_search_view,
};
use super::{DiagnosticCounts, WorkbenchView};
use crate::workbench_app::controller::{CommittedPaneHeights, GitLogViewData};
use crate::workbench_app::terminal::TerminalScreenView;

impl WorkbenchView {
    /// Creates an inert baseline adapter holding zero rows, documents, or diagnostics.
    pub(crate) fn empty_adapter() -> Self {
        Self {
            title: String::new(),
            explorer_rows: Vec::new(),
            explorer_total_rows: 0,
            explorer_scroll_offset: 0,
            explorer_intra_row_offset_px: 0.0,
            editor_lines: Vec::new(),
            sticky_headers: Vec::new(),
            editor_total_lines: 0,
            editor_display_rows: 0,
            folding: kode_editor::FoldingMap::default(),
            editor_error: None,
            #[cfg(test)]
            editor_scroll_line: 0,
            editor_scroll_col: 0,
            tabs: Vec::new(),
            active_path: String::new(),
            breadcrumb: String::new(),
            diff_path: None,
            has_active_document: false,
            branch: String::new(),
            #[cfg(test)]
            changes: 0,
            cursor_line: 0,
            cursor_column: 0,
            selected_chars: 0,
            encoding: "UTF-8",
            eol: "LF",
            language: "Plain Text",
            vim_badge: None,
            vim_pending: String::new(),
            vim_ex_line: None,
            preview_label: "No Preview",
            preview_tab_label: None,
            preview_snapshot: None,
            terminal: TerminalScreenView::default(),
            search: empty_search_view(),
            outline: Vec::new(),
            outline_total: 0,
            commit_entries: Arc::from(Vec::new()),
            commit_folders: Arc::new(BTreeMap::new()),
            branches: Arc::new(BranchList::default()),
            repo_op_state: RepoOpState::Normal,
            diagnostics: DiagnosticCounts::default(),
            project_diagnostics: DiagnosticCounts::default(),
            problems_current: Vec::new(),
            problems_project: Vec::new(),
            close: None,
            diff: None,
            git_log: GitLogViewData::empty(),
            pane_heights: CommittedPaneHeights::default(),
        }
    }

    /// Adapts `TopbarView` for `emit::topbar::emit`.
    pub(crate) fn for_topbar(view: &TopbarView, has_active_document: bool) -> Self {
        let mut out = Self::empty_adapter();
        out.title = view.title.clone();
        out.branch = view.branch.clone();
        out.branches = Arc::clone(&view.branches);
        out.repo_op_state = view.repo_op_state;
        out.has_active_document = has_active_document;
        out
    }

    /// Adapts `LeftPanelView` for `emit::project::emit_left_region`.
    pub(crate) fn for_left(
        view: &LeftPanelView,
        pane_heights: CommittedPaneHeights,
        branches: Option<Arc<BranchList>>,
        repo_op_state: RepoOpState,
        cursor_line: u64,
        active_path: String,
    ) -> Self {
        let mut out = Self::empty_adapter();
        out.explorer_rows = view.explorer_rows.to_vec();
        out.explorer_total_rows = view.explorer_total_rows;
        out.explorer_scroll_offset = view.explorer_scroll_offset;
        out.explorer_intra_row_offset_px = view.explorer_intra_row_offset_px;
        out.commit_entries = Arc::clone(&view.commit_entries);
        out.commit_folders = Arc::clone(&view.commit_folders);
        if let Some(search) = &view.search {
            out.search = search.clone();
        }
        out.outline = view.outline.to_vec();
        out.outline_total = view.outline_total;
        out.pane_heights = pane_heights;
        if let Some(branches) = branches {
            out.branches = branches;
        }
        out.repo_op_state = repo_op_state;
        out.cursor_line = cursor_line;
        out.active_path = active_path;
        if let Some(tool) = &view.dock_tool {
            apply_docked_tool(&mut out, tool);
        }
        out
    }

    /// Adapts `EditorAreaView` for `emit::editor::emit`.
    pub(crate) fn for_editor(
        view: &EditorAreaView,
        problems_current: Vec<crate::workbench_app::lsp::ProblemItemView>,
    ) -> Self {
        let mut out = Self::empty_adapter();
        out.tabs = view.tabs.to_vec();
        out.active_path = view.active_path.clone();
        out.has_active_document = view.has_active_document;
        out.editor_lines = view.editor_lines.to_vec();
        out.sticky_headers = view.sticky_headers.to_vec();
        out.editor_total_lines = view.editor_total_lines;
        out.editor_display_rows = view.editor_display_rows;
        out.folding = (*view.folding).clone();
        out.editor_error = view.editor_error.clone();
        #[cfg(test)]
        {
            out.editor_scroll_line = view.editor_scroll_line;
        }
        out.editor_scroll_col = view.editor_scroll_col;
        out.cursor_line = view.cursor_line;
        out.cursor_column = view.cursor_column;
        out.preview_label = view.preview_label;
        out.preview_tab_label = view.preview_tab_label.clone();
        out.preview_snapshot = view.preview_snapshot.clone();
        out.diff = view.diff.as_deref().cloned();
        out.pane_heights = view.pane_heights;
        out.problems_current = problems_current;
        out
    }

    /// Adapts `BottomPanelView` for `emit::bottom::emit`.
    pub(crate) fn for_bottom(view: &BottomPanelView) -> Self {
        let mut out = Self::empty_adapter();
        if let Some(term) = &view.terminal {
            out.terminal = (**term).clone();
        }
        if let Some(log) = &view.git_log {
            out.git_log = (**log).clone();
        }
        out.diagnostics = view.diagnostics;
        out.project_diagnostics = view.project_diagnostics;
        out.problems_current = view.problems_current.to_vec();
        out.problems_project = view.problems_project.to_vec();
        if let Some(search) = &view.search {
            out.search = search.clone();
        }
        out.commit_entries = Arc::clone(&view.commit_entries);
        out.commit_folders = Arc::clone(&view.commit_folders);
        out.pane_heights = view.pane_heights;
        if let Some(tool) = &view.dock_tool {
            apply_docked_tool(&mut out, tool);
        }
        out
    }

    /// Adapts `RightPanelView` for `emit::project::emit_right_region`.
    pub(crate) fn for_right(
        view: &RightPanelView,
        pane_heights: CommittedPaneHeights,
        cursor_line: u64,
        active_path: String,
    ) -> Self {
        let mut out = Self::empty_adapter();
        out.outline = view.outline.to_vec();
        out.outline_total = view.outline_total;
        out.preview_label = view.preview_label;
        out.preview_tab_label = view.preview_tab_label.clone();
        out.preview_snapshot = view.preview_snapshot.clone();
        out.pane_heights = pane_heights;
        out.cursor_line = cursor_line;
        out.active_path = active_path;
        if let Some(tool) = &view.dock_tool {
            apply_docked_tool(&mut out, tool);
        }
        out
    }

    /// Adapts `StatusView` for `emit::statusbar::emit`.
    pub(crate) fn for_status(view: &StatusView) -> Self {
        let mut out = Self::empty_adapter();
        out.active_path = view.active_path.clone();
        out.breadcrumb = view.breadcrumb.clone();
        out.diff_path = view.diff_path.clone();
        out.has_active_document = view.has_active_document;
        out.cursor_line = view.cursor_line;
        out.cursor_column = view.cursor_column;
        out.selected_chars = view.selected_chars;
        out.encoding = view.encoding;
        out.eol = view.eol;
        out.language = view.language;
        out.vim_badge = view.vim_badge;
        out.vim_pending = view.vim_pending.clone();
        out.vim_ex_line = view.vim_ex_line.clone();
        out.diagnostics = view.diagnostics;
        out.outline = view.outline.clone();
        out
    }

    /// Adapts `OverlayView` for `emit::overlays::emit`.
    pub(crate) fn for_overlay(
        view: &OverlayView,
        terminal_menu_open: bool,
        picker_doc_meta: Option<(&'static str, &'static str, &'static str)>,
    ) -> Self {
        let mut out = Self::empty_adapter();
        out.title = view.title.clone();
        out.branch = view.branch.clone();
        out.branches = Arc::clone(&view.branches);
        out.repo_op_state = view.repo_op_state;
        out.close = view.close.clone();
        if let Some(search) = &view.search {
            out.search = search.clone();
        }
        if let Some(log) = &view.git_log {
            out.git_log = (**log).clone();
        }
        out.tabs = view.tabs.to_vec();
        out.commit_entries = Arc::clone(&view.commit_entries);
        out.editor_total_lines = view.editor_total_lines;
        out.cursor_line = view.cursor_line;
        out.cursor_column = view.cursor_column;
        if let Some(folding) = &view.folding {
            out.folding = (**folding).clone();
        }
        out.terminal.menu_open = terminal_menu_open;
        if let Some((eol, encoding, language)) = picker_doc_meta {
            out.eol = eol;
            out.encoding = encoding;
            out.language = language;
        }
        out
    }

    /// Test-only helper reassembling a combined `WorkbenchView` for D5 parity assertions.
    #[cfg(test)]
    pub(crate) fn from_regions_for_test(regions: &super::regions::RegionalViews) -> Self {
        let mut out = Self::for_editor(&regions.editor, regions.bottom.problems_current.to_vec());
        out.title = regions.topbar.title.clone();
        out.branch = regions.topbar.branch.clone();
        out.branches = Arc::clone(&regions.topbar.branches);
        out.repo_op_state = regions.topbar.repo_op_state;
        out.explorer_rows = regions.left.explorer_rows.to_vec();
        out.explorer_total_rows = regions.left.explorer_total_rows;
        out.explorer_scroll_offset = regions.left.explorer_scroll_offset;
        out.explorer_intra_row_offset_px = regions.left.explorer_intra_row_offset_px;
        if !regions.left.commit_entries.is_empty() {
            out.commit_entries = Arc::clone(&regions.left.commit_entries);
        } else if !regions.bottom.commit_entries.is_empty() {
            out.commit_entries = Arc::clone(&regions.bottom.commit_entries);
        } else if !regions.overlay.commit_entries.is_empty() {
            out.commit_entries = Arc::clone(&regions.overlay.commit_entries);
        }
        if !regions.left.commit_folders.is_empty() {
            out.commit_folders = Arc::clone(&regions.left.commit_folders);
        } else if !regions.bottom.commit_folders.is_empty() {
            out.commit_folders = Arc::clone(&regions.bottom.commit_folders);
        }
        #[cfg(test)]
        {
            out.changes = out.commit_entries.len();
        }
        if let Some(search) = regions
            .left
            .search
            .as_ref()
            .or(regions.bottom.search.as_ref())
            .or(regions.overlay.search.as_ref())
        {
            out.search = search.clone();
        }
        if !regions.right.outline.is_empty() || regions.right.outline_total > 0 {
            out.outline = regions.right.outline.to_vec();
            out.outline_total = regions.right.outline_total;
        } else {
            out.outline = regions.left.outline.to_vec();
            out.outline_total = regions.left.outline_total;
        }
        if let Some(term) = &regions.bottom.terminal {
            out.terminal = (**term).clone();
        }
        if let Some(log) = regions
            .bottom
            .git_log
            .as_ref()
            .or(regions.overlay.git_log.as_ref())
        {
            out.git_log = (**log).clone();
        }
        out.breadcrumb = regions.status.breadcrumb.clone();
        out.diff_path = regions.status.diff_path.clone();
        out.selected_chars = regions.status.selected_chars;
        out.encoding = regions.status.encoding;
        out.eol = regions.status.eol;
        out.language = regions.status.language;
        out.vim_badge = regions.status.vim_badge;
        out.vim_pending = regions.status.vim_pending.clone();
        out.vim_ex_line = regions.status.vim_ex_line.clone();
        out.diagnostics = regions.status.diagnostics;
        out.project_diagnostics = regions.bottom.project_diagnostics;
        out.problems_project = regions.bottom.problems_project.to_vec();
        out.close = regions.overlay.close.clone();
        for tool in [
            regions.left.dock_tool.as_ref(),
            regions.right.dock_tool.as_ref(),
            regions.bottom.dock_tool.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            apply_docked_tool(&mut out, tool);
        }
        out
    }
}

/// Copies a relocated dock tool payload into the adapter without cloning unrelated subsystems.
fn apply_docked_tool(out: &mut WorkbenchView, tool: &DockedToolView) {
    match tool {
        DockedToolView::Explorer {
            rows,
            total_rows,
            scroll_offset,
            intra_row_offset_px,
        } => {
            out.explorer_rows = rows.to_vec();
            out.explorer_total_rows = *total_rows;
            out.explorer_scroll_offset = *scroll_offset;
            out.explorer_intra_row_offset_px = *intra_row_offset_px;
        }
        DockedToolView::Commit { entries, folders } => {
            out.commit_entries = Arc::clone(entries);
            out.commit_folders = Arc::clone(folders);
        }
        DockedToolView::Search(search) => {
            out.search = search.clone();
        }
        DockedToolView::Outline { rows, total } => {
            out.outline = rows.to_vec();
            out.outline_total = *total;
        }
        DockedToolView::Terminal { screen, .. } => {
            out.terminal = (**screen).clone();
        }
        DockedToolView::GitLog(log) => {
            out.git_log = (**log).clone();
        }
        DockedToolView::Problems {
            diagnostics,
            project_diagnostics,
            current,
            project,
        } => {
            out.diagnostics = *diagnostics;
            out.project_diagnostics = *project_diagnostics;
            out.problems_current = current.to_vec();
            out.problems_project = project.to_vec();
        }
    }
}
