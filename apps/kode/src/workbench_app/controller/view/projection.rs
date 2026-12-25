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
use crate::theme::metrics::TOP_BAR;
use super::super::super::shell_state::{
    DIFF_TOOLBAR_HEIGHT_PX, DrawerMode, EDITOR_LINE_HEIGHT_PX, EDITOR_SURFACE_PAD_BOTTOM_PX,
    EDITOR_SURFACE_PAD_TOP_PX, STATUSBAR_HEIGHT_PX, TABBAR_HEIGHT_PX, VERTICAL_CHROME_GAPS_PX,
    split_bottom_height,
};
use super::super::super::syntax::{LineWindow, language_label, visible_editor_lines_window};
use super::super::KodeWorkbench;
use super::tabs::build_tabs;

impl KodeWorkbench {
    /// Preserves the Wave 3 default snapshot used by existing acceptance consumers.
    #[cfg(test)]
    pub(crate) fn view(&mut self) -> WorkbenchView {
        self.view_for_viewport(Size::new(Px(1440.0), Px(900.0)), DrawerMode::Hidden)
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
            terminal_visible_rows_for_area(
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
        let (editor_lines, editor_error) = editor_projection(
            active,
            &active_path,
            LineWindow {
                start_line: clamped_scroll_line,
                max_lines: editor_line_budget(viewport.height.0, drawer, diff_toolbar),
                start_col: view_state.scroll_col,
                max_cols: approx_visible_cols(viewport.width.0),
                cursor_offset: active.map(|_| view_state.offset),
            },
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
            editor_lines,
            editor_total_lines: active.map_or(0, |tab| tab.buffer().line_count()),
            editor_error,
            #[cfg(test)]
            editor_scroll_line: clamped_scroll_line,
            editor_scroll_col: view_state.scroll_col,
            tabs: build_tabs(&self.registry),
            breadcrumb: short_breadcrumb(&active_path),
            language: language_label(&active_path),
            active_path,
            has_active_document: active.is_some(),
            branch: self.git.branch().to_string(),
            #[cfg(test)]
            changes: self.git.change_count(),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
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
            git_log: self.git_log.git_log_projection(),
        }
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
            rows
        });
        let total = rows.len();
        let visible_rows = explorer_visible_rows(viewport_height, drawer, diff_toolbar);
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
        let visible_rows = crate::workbench_app::shell_state::side_dock_visible_rows(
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
            let visible_rows = crate::workbench_app::shell_state::side_dock_visible_rows(
                viewport_height,
                drawer,
                diff_toolbar,
                40.0,
                24.0,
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

/// Computes vertical editor realization from the exact quantized bottom-drawer height.
///
/// The upper row owns the 6px vertical padding (`VERTICAL_CHROME_GAPS_PX`), so no extra
/// split-only gap is deducted here.
pub(crate) fn editor_line_budget(
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
) -> u64 {
    if drawer == DrawerMode::FullBody || !viewport_height.is_finite() {
        return 0;
    }
    let bottom_height = if drawer == DrawerMode::Split {
        split_bottom_height(viewport_height, diff_toolbar)
    } else {
        0.0
    };
    let diff_extra = if diff_toolbar && drawer == DrawerMode::Split {
        DIFF_TOOLBAR_HEIGHT_PX
    } else {
        0.0
    };
    let reserved = TOP_BAR
        + STATUSBAR_HEIGHT_PX
        + TABBAR_HEIGHT_PX
        + EDITOR_SURFACE_PAD_TOP_PX
        + EDITOR_SURFACE_PAD_BOTTOM_PX
        + VERTICAL_CHROME_GAPS_PX
        + bottom_height
        + diff_extra;
    let available = (viewport_height - reserved).max(0.0);
    (available / EDITOR_LINE_HEIGHT_PX).floor().max(0.0) as u64
}

/// Computes a conservative horizontal column count for bounded single-line slicing.
fn approx_visible_cols(viewport_width: f32) -> usize {
    if !viewport_width.is_finite() {
        return 120;
    }
    ((viewport_width / 7.0).ceil().max(40.0) as usize).min(512)
}

/// Total vertical chrome inside the Terminal drawer (`header 32 + tabs 30 + status 30 + pad 16`).
pub(crate) const TERMINAL_CHROME_OVERHEAD_PX: f32 = 108.0;
/// Fixed rendered height of each monospace terminal row.
pub(crate) const TERMINAL_ROW_HEIGHT_PX: f32 = 22.0;

/// Computes visible 22px terminal rows from the terminal's actual dock placement.
pub(crate) fn terminal_visible_rows_for_area(
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
    area: crate::workbench_app::shell_state::DockArea,
) -> usize {
    if !viewport_height.is_finite() {
        return 0;
    }
    let body_height = if area != crate::workbench_app::shell_state::DockArea::Bottom {
        let bottom_h = if drawer == DrawerMode::Split {
            split_bottom_height(viewport_height, diff_toolbar)
        } else {
            0.0
        };
        let diff_extra = if drawer == DrawerMode::Split && diff_toolbar {
            DIFF_TOOLBAR_HEIGHT_PX
        } else {
            0.0
        };
        viewport_height
            - TOP_BAR
            - STATUSBAR_HEIGHT_PX
            - VERTICAL_CHROME_GAPS_PX
            - bottom_h
            - diff_extra
            - TERMINAL_CHROME_OVERHEAD_PX
    } else if drawer == DrawerMode::Hidden {
        return 0;
    } else if drawer == DrawerMode::FullBody {
        viewport_height - TOP_BAR - STATUSBAR_HEIGHT_PX - TERMINAL_CHROME_OVERHEAD_PX
    } else {
        split_bottom_height(viewport_height, diff_toolbar) - TERMINAL_CHROME_OVERHEAD_PX
    };
    if body_height < TERMINAL_ROW_HEIGHT_PX {
        return 0;
    }
    ((body_height / TERMINAL_ROW_HEIGHT_PX).floor() as usize).min(48)
}

/// Computes the count of Explorer rows that fit fully inside the allocated panel body.
pub(crate) fn explorer_visible_rows(
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
) -> usize {
    if drawer == DrawerMode::FullBody || !viewport_height.is_finite() {
        return 0;
    }
    let bottom_height = if drawer == DrawerMode::Split {
        split_bottom_height(viewport_height, diff_toolbar)
    } else {
        0.0
    };
    let diff_extra = if drawer == DrawerMode::Split && diff_toolbar {
        DIFF_TOOLBAR_HEIGHT_PX
    } else {
        0.0
    };
    let available = (viewport_height
        - TOP_BAR
        - STATUSBAR_HEIGHT_PX
        - 32.0
        - VERTICAL_CHROME_GAPS_PX
        - bottom_height
        - diff_extra)
        .max(0.0);
    usize::try_from((available / 24.0).floor().max(0.0) as u64).unwrap_or(0)
}

/// Keeps the statusbar breadcrumb short at a valid Unicode scalar boundary.
fn short_breadcrumb(path: &str) -> String {
    let count = path.chars().count();
    if count <= 48 {
        return path.to_string();
    }
    let tail: String = path.chars().skip(count - 47).collect();
    format!("…{tail}")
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
        encoding_label(tab.buffer().metadata().encoding())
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
