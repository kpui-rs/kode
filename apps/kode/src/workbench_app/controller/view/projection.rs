// @author kongweiguang

//! Bounded v7 workbench projections derived from actual viewport and drawer geometry.

use kode_buffer::LineEnding;
use kode_editor::SymbolKind;
use kpui::prelude::{Px, Size};

use super::super::super::editor::DocumentTab;
use super::super::super::model::{
    CloseView, DiagnosticCounts, EditorLineView, OutlineRow, SearchHitView, SearchView,
    SyntaxSpanView, WorkbenchView, encoding_label,
};
use super::super::super::shell_state::DrawerMode;
use super::super::super::syntax::{
    LineWindow, language_label, visible_editor_lines_window_with_spans,
};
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

    /// Returns the projected Explorer row count used by wheel and scrollbar calculations.
    pub(crate) fn explorer_total_rows(&self, filter: &str) -> usize {
        self.with_explorer_projected_rows(filter, <[_]>::len)
    }

    /// Returns the selected Explorer row index in the same projection used for rendering.
    pub(crate) fn selected_explorer_row_index(&self, filter: &str) -> Option<usize> {
        self.with_explorer_projected_rows(filter, |rows| rows.iter().position(|row| row.selected))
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
            None,
            None,
            self.pane_heights.terminal_visible_rows(
                viewport.height.0,
                drawer,
                self.is_diff_toolbar_active(),
                crate::workbench_app::shell_state::DockArea::Bottom,
            ),
        )
    }

    /// Builds chrome with an explicit terminal row budget derived from the terminal's actual dock.
    #[allow(
        clippy::too_many_lines,
        reason = "The workbench snapshot aggregates many independent pane fields"
    )]
    pub(crate) fn view_for_viewport_with_terminal_rows(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
        panes: &crate::workbench_app::shell_state::PaneScrollOffsets,
        explorer_filter: Option<&str>,
        explorer_anchor: Option<&crate::explorer::scroll_anchor::ExplorerScrollAnchor>,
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
        let (
            explorer_rows,
            explorer_total_rows,
            explorer_scroll_offset,
            explorer_intra_row_offset_px,
        ) = self.explorer_projection(
            viewport.height.0,
            drawer,
            diff_toolbar,
            panes.explorer,
            explorer_filter,
            explorer_anchor,
        );
        let (outline, outline_total) =
            self.outline_projection(viewport.height.0, drawer, diff_toolbar, panes.outline);
        let font_size = crate::theme::metrics::CODE_FONT;
        let row_height = crate::theme::metrics::code_line_height_px(font_size);
        let visible_lines = self.pane_heights.editor_visible_lines_with_row_height(
            viewport.height.0,
            drawer,
            diff_toolbar,
            row_height,
        );
        let (editor_lines, editor_error, sticky_headers, selected_chars) = self
            .project_editor_slice(
                active,
                &active_path,
                clamped_scroll_line,
                visible_lines,
                &view_state,
                viewport.width.0,
            );
        let (errors, warnings) = self.lsp.diagnostic_counts();
        let (proj_errors, proj_warnings) = self.lsp.project_diagnostic_counts();
        let close = self
            .pending_close_report()
            .map(|report| CloseView::from_report(report, self.has_unsavable_dirty_documents()));
        WorkbenchView {
            title: self.workspace_title(),
            explorer_rows,
            explorer_total_rows,
            explorer_scroll_offset,
            explorer_intra_row_offset_px,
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
    ) -> (
        Vec<EditorLineView>,
        Option<String>,
        Vec<crate::workbench_app::model::StickyHeaderView>,
        usize,
    ) {
        let window = LineWindow {
            start_line,
            max_lines,
            start_col: view_state.scroll_col,
            max_cols: approx_visible_cols(viewport_width),
            cursor_offset: active.map(|_| view_state.offset),
        };
        let cached = active.and_then(|tab| {
            self.editor.syntax_spans_for_window(
                tab.document_id(),
                tab.buffer(),
                active_path,
                window,
            )
        });
        let (lines, error) = editor_projection(active, active_path, window, cached.as_deref());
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
        filter: Option<&str>,
        anchor: Option<&crate::explorer::scroll_anchor::ExplorerScrollAnchor>,
    ) -> (Vec<crate::explorer::ExplorerRow>, usize, usize, f32) {
        if !self.explorer.is_mounted() || drawer == DrawerMode::FullBody {
            return (Vec::new(), 0, 0, 0.0);
        }
        let visible_rows = crate::explorer::viewport::visible_rows(
            self.pane_heights,
            viewport_height,
            drawer,
            diff_toolbar,
            filter.is_some(),
        );
        self.with_explorer_projected_rows(filter.unwrap_or(""), |rows| {
            let total = rows.len();
            let (resolved, intra) = anchor
                .filter(|anchor| {
                    anchor.anchor_key.is_some() && anchor.fallback_ordinal == scroll_offset
                })
                .map_or((scroll_offset, 0.0), |anchor| {
                    self.resolve_explorer_anchor(anchor, rows, visible_rows)
                });
            let vp = crate::workbench_app::shell_state::ListViewport::new(
                resolved,
                visible_rows,
                2,
                total,
            );
            let intra = if vp.first_visible == resolved {
                intra
            } else {
                0.0
            };
            (
                rows[vp.visible_range()].to_vec(),
                total,
                vp.first_visible,
                intra,
            )
        })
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
    cached: Option<&[Option<Vec<SyntaxSpanView>>]>,
) -> (Vec<EditorLineView>, Option<String>) {
    if window.max_lines == 0 {
        return (Vec::new(), None);
    }
    let Some(tab) = active else {
        return (Vec::new(), None);
    };
    match visible_editor_lines_window_with_spans(tab.buffer(), path, window, cached) {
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
    let Some((start, end)) = selection else {
        return 0;
    };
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
