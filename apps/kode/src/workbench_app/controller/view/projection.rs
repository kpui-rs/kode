// @author kongweiguang

//! Bounded v7 workbench projections derived from actual viewport and drawer geometry.

use kode_buffer::LineEnding;
use kode_editor::SymbolKind;
use kpui::prelude::{Px, Size};

use super::super::super::editor::DocumentTab;
use super::super::super::model::{
    CloseView, DiagnosticCounts, EditorLineView, OutlineRow, SearchHitView, SearchView,
    WorkbenchView, encoding_label,
};
use super::super::super::shell_state::DrawerMode;
use super::super::super::syntax::{LineWindow, language_label, visible_editor_lines_window};
use super::super::KodeWorkbench;
use super::tabs::build_tabs;

impl KodeWorkbench {
    /// Preserves the Wave 3 default snapshot used by existing acceptance consumers.
    #[cfg(test)]
    pub(crate) fn view(&mut self) -> WorkbenchView {
        self.view_for_viewport(Size::new(Px(1440.0), Px(900.0)), DrawerMode::Hidden)
    }

    /// Returns the canonical workspace root directory path.
    pub(crate) fn workspace_root_path(&self) -> &std::path::Path {
        &self.root
    }

    /// Returns the active document's workspace-relative display path, or empty when none is open.
    pub(crate) fn active_relative_path(&self) -> String {
        self.active_tab()
            .map(|tab| tab.display_path().to_string())
            .unwrap_or_default()
    }

    /// Returns live tab `ViewId` raw values in registry order for tab-rail reorder/scroll.
    pub(crate) fn live_tab_view_ids(&self) -> Vec<u64> {
        build_tabs(&self.registry)
            .into_iter()
            .map(|tab| tab.view_id.raw())
            .collect()
    }

    /// Returns the unwindowed Explorer snapshot row count for wheel scroll clamping.
    pub(crate) fn explorer_total_rows(&self) -> usize {
        if !self.explorer.is_mounted() {
            return 0;
        }
        self.explorer.snapshot().rows.len()
    }

    /// Returns the selected Explorer row index inside the full snapshot, if any.
    pub(crate) fn selected_explorer_row_index(&self) -> Option<usize> {
        if !self.explorer.is_mounted() {
            return None;
        }
        self.explorer
            .snapshot()
            .rows
            .iter()
            .position(|row| row.selected)
    }

    /// Returns whether Explorer still has asynchronous directory expansion work pending.
    pub(crate) fn explorer_has_pending(&self) -> bool {
        self.explorer.has_pending()
    }

    /// Builds chrome from visible slices only; no whole-document read is needed for emission.
    pub(crate) fn view_for_viewport(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
    ) -> WorkbenchView {
        let default_scroll = crate::workbench_app::shell_state::PaneScrollOffsets::default();
        self.view_for_viewport_with_panes(viewport, drawer, &default_scroll)
    }

    /// Builds chrome with explicit per-pane viewport scroll offsets so long lists stay reachable.
    pub(crate) fn view_for_viewport_with_panes(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
        panes: &crate::workbench_app::shell_state::PaneScrollOffsets,
    ) -> WorkbenchView {
        self.view_for_viewport_with_terminal_rows(
            viewport,
            drawer,
            panes,
            self.pane_heights.terminal_visible_rows(
                viewport.height.0,
                drawer,
                self.is_diff_toolbar_active(),
                crate::workbench_app::shell_state::DockArea::Bottom,
            ),
        )
    }

    /// Builds chrome with an explicit terminal row budget derived from the terminal's actual dock.
    pub(crate) fn view_for_viewport_with_terminal_rows(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
        panes: &crate::workbench_app::shell_state::PaneScrollOffsets,
        term_rows: usize,
    ) -> WorkbenchView {
        let active = self.active_tab();
        let active_path = active
            .map(|tab| tab.display_path().to_string())
            .unwrap_or_default();
        let view_state = self.active_view_state();
        let max_scroll = active.map_or(0, |tab| tab.buffer().line_count().saturating_sub(1));
        let clamped_scroll_line = view_state.scroll_line.min(max_scroll);
        let diff_toolbar = self.is_diff_toolbar_active();
        let (explorer_rows, explorer_total_rows) =
            self.explorer_projection(viewport.height.0, drawer, diff_toolbar, panes.explorer);
        let (outline, outline_total) =
            self.outline_projection(viewport.height.0, drawer, diff_toolbar, panes.outline);
        let visible_lines = self.pane_heights.editor_visible_lines_with_row_height(
            viewport.height.0,
            drawer,
            diff_toolbar,
            self.editor_row_height_px(),
        );
        let (editor_lines, editor_error, sticky_headers, selected_chars) = self.project_editor_slice(
            active, &active_path, clamped_scroll_line, visible_lines, &view_state, viewport.width.0,
        );
        let (errors, warnings) = self.lsp.diagnostic_counts();
        let (proj_errors, proj_warnings) = self.lsp.project_diagnostic_counts();
        let close = self.pending_close_report().map(|report| CloseView::from_report(report, self.has_unsavable_dirty_documents()));
        WorkbenchView {
            title: self.workspace_title(),
            explorer_rows,
            explorer_total_rows,
            editor_lines,
            sticky_headers,
            editor_total_lines: active.map_or(0, |tab| tab.buffer().line_count()),
            editor_error,
            #[cfg(test)]
            editor_scroll_line: clamped_scroll_line,
            editor_scroll_col: view_state.scroll_col,
            tabs: build_tabs(&self.registry),
            breadcrumb: active_path.clone(),
            language: language_label(&active_path),
            active_path,
            has_active_document: active.is_some(),
            branch: self.git.branch().to_string(),
            #[cfg(test)]
            changes: self.git.change_count(),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            selected_chars,
            encoding: active_encoding(active),
            eol: active_eol(active),
            vim_badge: self.editor.vim_badge_label(),
            vim_pending: self.editor.vim_pending_seq(),
            vim_ex_line: self.editor.vim_ex_line(),
            preview_label: self.preview.active_label(),
            preview_tab_label: self
                .preview
                .source_path()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .map(str::to_owned),
            preview_snapshot: self.preview_snapshot(),
            terminal: self.terminal.screen_view(term_rows),
            search: self.search_projection(viewport.height.0, drawer, diff_toolbar, panes.search),
            outline,
            outline_total,
            commit_entries: self.git.commit_entries().to_vec(),
            commit_folders: self.git.folder_summaries().clone(),
            branches: self.git.branches().clone(),
            repo_op_state: self.git.repo_op_state(),
            diagnostics: DiagnosticCounts { errors, warnings },
            project_diagnostics: DiagnosticCounts {
                errors: proj_errors,
                warnings: proj_warnings,
            },
            problems_current: self.problems_projection(false),
            problems_project: self.problems_projection(true),
            close,
            diff: self.git_log.diff_projection(),
            git_log: self.git_log_view_data(),
            pane_heights: self.pane_heights,
        }
    }

    /// Projects visible editor lines, sticky headers, and selection char count together.
    fn project_editor_slice(
        &self,
        active: Option<&DocumentTab>,
        active_path: &str,
        start_line: u64,
        max_lines: u64,
        view_state: &crate::workbench_app::controller::cursor::ViewCursorState,
        viewport_width: f32,
    ) -> (Vec<EditorLineView>, Option<String>, Vec<crate::workbench_app::model::StickyHeaderView>, usize) {
        let (lines, error) = editor_projection(
            active,
            active_path,
            LineWindow {
                start_line,
                max_lines,
                start_col: view_state.scroll_col,
                max_cols: approx_visible_cols(viewport_width),
                cursor_offset: active.map(|_| view_state.offset),
            },
        );
        let sticky = active.map_or_else(Vec::new, |tab| {
            crate::workbench_app::emit::editor::sticky_scroll::compute_sticky_headers(
                tab.buffer(),
                active_path,
                start_line.saturating_add(1),
                max_lines as usize,
            )
        });
        let selected = compute_selected_chars(active, view_state.selection_range());
        (lines, error, sticky, selected)
    }

    /// Projects Git Log view data while reporting loading during startup hydration.
    fn git_log_view_data(&self) -> crate::workbench_app::controller::GitLogViewData {
        let mut data = self.git_log.git_log_projection();
        if self.is_startup_hydrating() && !data.available {
            data.loading = true;
        }
        data
    }

    /// Applies live Git badges via generation-gated cache and slices only visible rows.
    fn explorer_projection(
        &self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        scroll_offset: usize,
    ) -> (Vec<crate::explorer::ExplorerRow>, usize) {
        if !self.explorer.is_mounted() || drawer == DrawerMode::FullBody {
            return (Vec::new(), 0);
        }
        let key = super::ExplorerProjectionKey {
            workspace_gen: self.workspace_gen(),
            index_gen: self.explorer.index_gen(),
            git_gen: self.git.git_gen(),
            diag_gen: self.lsp.diagnostics_count() as u64,
            dirty_set_rev: 0,
            filter_rev: 0,
            compact_folders: true,
        };
        let mut cache = self.explorer_cache.borrow_mut();
        let rows = cache.get_or_rebuild(key, || {
            let mut rows = self.explorer.snapshot().rows;
            for row in &mut rows {
                if let Some(status) = self.git.status_for(&row.path) {
                    row.status = status;
                    row.badge = status.badge_text();
                }
            }
            crate::explorer::propagate_dirty_status(&mut rows);
            for (idx, (display_name, abs_path)) in
                self.secondary_workspace_roots().into_iter().enumerate()
            {
                let raw_key = (1_u64 << 60).saturating_add(idx as u64 + 1);
                if let Some(key) = kpui::prelude::RowKey::new(raw_key) {
                    rows.push(crate::explorer::ExplorerRow {
                        key,
                        path: abs_path,
                        label: display_name,
                        depth: 0,
                        expanded: false,
                        has_children: true,
                        status: kode_core::workspace::GitFileStatus::Clean,
                        badge: None,
                        selected: false,
                        dirty_descendant: false,
                    });
                }
            }
            rows
        });
        let total = rows.len();
        let visible_rows = self.pane_heights.side_panel_visible_rows(
            self.pane_heights.explorer_tree_px,
            viewport_height,
            drawer,
            diff_toolbar,
            0.0,
            26.0,
        );
        let vp = crate::workbench_app::shell_state::ListViewport::new(
            scroll_offset,
            visible_rows,
            2,
            total,
        );
        let range = vp.visible_range();
        (rows[range].to_vec(), total)
    }

    /// Projects only the viewport-bounded search rows directly from the full retained hit list.
    fn search_projection(
        &self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        scroll_offset: usize,
    ) -> SearchView {
        let metadata = self.search.metadata();
        let all_hits = self.search.hits();
        let visible_rows = self.pane_heights.side_panel_visible_rows(
            self.pane_heights.search_px,
            viewport_height,
            drawer,
            diff_toolbar,
            110.0,
            24.0,
        );
        let vp = crate::workbench_app::shell_state::ListViewport::new(
            scroll_offset,
            visible_rows,
            2,
            all_hits.len(),
        );
        let range = vp.visible_range();
        SearchView {
            state: self.search.state(),
            total_hits: all_hits.len().max(metadata.hit_count),
            hits: all_hits[range]
                .iter()
                .map(|hit| SearchHitView {
                    path: hit.path.clone(),
                    line: hit.line,
                    column: hit.column,
                    matched_text: hit.matched_text.clone(),
                    snippet: std::sync::Arc::clone(&hit.snippet),
                    snippet_match_bytes: hit.snippet_match_bytes.clone(),
                })
                .collect(),
            files_scanned: metadata.files_scanned,
            truncated: metadata.truncated,
        }
    }

    /// Projects viewport-bounded declarations directly from the full indexed symbol list.
    fn outline_projection(
        &self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        scroll_offset: usize,
    ) -> (Vec<OutlineRow>, usize) {
        self.editor.symbols().map_or((Vec::new(), 0), |symbols| {
            let decls = symbols.declarations();
            let total = decls.len();
            let visible_rows = self.pane_heights.side_panel_visible_rows(
                self.pane_heights.outline_px,
                viewport_height,
                drawer,
                diff_toolbar,
                40.0,
                26.0,
            );
            let vp = crate::workbench_app::shell_state::ListViewport::new(
                scroll_offset,
                visible_rows,
                2,
                total,
            );
            let slice = decls[vp.visible_range()]
                .iter()
                .map(|declaration| OutlineRow {
                    name: declaration.name().to_string(),
                    kind: symbol_kind_label(declaration.kind()),
                    line: declaration.line().saturating_add(1),
                })
                .collect();
            (slice, total)
        })
    }
}

/// Reads the active visible line slice and contains failures as recoverable editor feedback.
fn editor_projection(
    active: Option<&DocumentTab>,
    path: &str,
    window: LineWindow,
) -> (Vec<EditorLineView>, Option<String>) {
    if window.max_lines == 0 {
        return (Vec::new(), None);
    }
    let Some(tab) = active else {
        return (Vec::new(), None);
    };
    match visible_editor_lines_window(tab.buffer(), path, window) {
        Ok(lines) => (lines, None),
        Err(error) => (Vec::new(), Some(error)),
    }
}

/// Computes a conservative horizontal column count for bounded single-line slicing.
fn approx_visible_cols(viewport_width: f32) -> usize {
    if !viewport_width.is_finite() {
        return 120;
    }
    ((viewport_width / 7.0).ceil().max(40.0) as usize).min(512)
}

/// Counts selected UTF-8 scalar chars safely (exact up to 256 KiB, byte delta beyond).
fn compute_selected_chars(active: Option<&DocumentTab>, selection: Option<(u64, u64)>) -> usize {
    const MAX_EXACT_BYTES: u64 = 256 * 1024;
    let Some(tab) = active else { return 0 };
    let Some((start, end)) = selection else { return 0 };
    if end <= start {
        return 0;
    }
    let span = end.saturating_sub(start);
    if span > MAX_EXACT_BYTES {
        return span as usize;
    }
    tab.buffer()
        .read_range(kode_buffer::ByteOffset(start), kode_buffer::ByteOffset(end))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map_or(span as usize, |text| text.chars().count())
}

/// Maps local declaration categories to compact Outline labels.
fn symbol_kind_label(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Function => "fn",
        SymbolKind::Struct => "struct",
        SymbolKind::Enum => "enum",
        SymbolKind::Trait => "trait",
        SymbolKind::Impl => "impl",
        SymbolKind::Class => "class",
        SymbolKind::Interface => "interface",
        SymbolKind::TypeAlias => "type",
        SymbolKind::Constant => "const",
        SymbolKind::Variable => "let",
        _ => "symbol",
    }
}

/// Maps the active buffer's encoding metadata to its status bar label.
fn active_encoding(active: Option<&DocumentTab>) -> &'static str {
    active.map_or("UTF-8", |tab| {
        let meta = tab.buffer().metadata();
        encoding_label(meta.encoding(), meta.has_bom())
    })
}

/// Maps the active buffer's line ending metadata to its status bar label.
fn active_eol(active: Option<&DocumentTab>) -> &'static str {
    active.map_or("LF", |tab| match tab.buffer().metadata().line_ending() {
        LineEnding::Lf => "LF",
        LineEnding::CrLf => "CRLF",
        LineEnding::Cr => "CR",
    })
}
