// @author kongweiguang

//! Bounded v7 workbench projections derived from actual viewport and drawer geometry.

use kode_buffer::LineEnding;
use kode_editor::SymbolKind;
use kpui::prelude::{Px, Size};

use super::super::super::editor::DocumentTab;
use super::super::super::model::{
    CloseView, CommitFileView, DiagnosticCounts, EditorLineView, OutlineRow, SearchHitView,
    SearchView, WorkbenchView, encoding_label,
};
use super::super::super::shell_state::{
    DIFF_TOOLBAR_HEIGHT_PX, DrawerMode, EDITOR_LINE_HEIGHT_PX, EDITOR_SURFACE_PAD_BOTTOM_PX,
    EDITOR_SURFACE_PAD_TOP_PX, STATUSBAR_HEIGHT_PX, TABBAR_HEIGHT_PX, TOPBAR_HEIGHT_PX,
    VERTICAL_CHROME_GAPS_PX, split_bottom_height,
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

    /// Builds chrome from visible slices only; no whole-document read is needed for emission.
    pub(crate) fn view_for_viewport(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
    ) -> WorkbenchView {
        self.view_for_viewport_scrolled(viewport, drawer, None)
    }

    /// Builds chrome starting at one explicit vertical editor scroll line.
    pub(crate) fn view_for_viewport_scrolled(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
        scroll_line_override: Option<u64>,
    ) -> WorkbenchView {
        let active_path = self
            .active_tab()
            .map(|tab| tab.display_path().to_string())
            .unwrap_or_default();
        let active = self.active_tab();
        let view_state = self.active_view_state();
        let scroll_line = scroll_line_override.unwrap_or(view_state.scroll_line);
        let max_scroll = active.map_or(0, |tab| tab.buffer().line_count().saturating_sub(1));
        let clamped_scroll_line = scroll_line.min(max_scroll);
        let diff_toolbar = self.is_diff_toolbar_active();
        let line_budget = editor_line_budget(viewport.height.0, drawer, diff_toolbar);
        let col_budget = approx_visible_cols(viewport.width.0);
        let (editor_lines, editor_error) = editor_projection(
            active,
            &active_path,
            LineWindow {
                start_line: clamped_scroll_line,
                max_lines: line_budget,
                start_col: view_state.scroll_col,
                max_cols: col_budget,
                cursor_offset: active.map(|_| view_state.offset),
            },
        );
        let (errors, warnings) = self.lsp.diagnostic_counts();
        let (proj_errors, proj_warnings) = self.lsp.project_diagnostic_counts();
        let unsavable = self.has_unsavable_dirty_documents();
        WorkbenchView {
            title: self
                .root
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .unwrap_or("workspace")
                .to_string(),
            explorer_rows: self.explorer_projection(viewport.height.0, drawer, diff_toolbar),
            editor_lines,
            editor_error,
            #[cfg(test)]
            editor_scroll_line: clamped_scroll_line,
            editor_scroll_col: view_state.scroll_col,
            tabs: build_tabs(&self.registry),
            breadcrumb: short_breadcrumb(&active_path),
            active_path: active_path.clone(),
            has_active_document: active.is_some(),
            branch: self.git.branch().to_string(),
            changes: self.git.change_count(),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            encoding: active.map_or("UTF-8", |tab| {
                encoding_label(tab.buffer().metadata().encoding())
            }),
            eol: active.map_or("LF", |tab| match tab.buffer().metadata().line_ending() {
                LineEnding::Lf => "LF",
                LineEnding::CrLf => "CRLF",
                LineEnding::Cr => "CR",
            }),
            language: language_label(&active_path),
            vim_badge: self.editor.vim_enabled().then_some("NORMAL"),
            preview_label: self.preview.active_label(),
            preview_snapshot: self.preview_snapshot(),
            terminal_label: self.terminal_projection(),
            search: self.search_projection(),
            outline: self.outline_projection(),
            commit_files: self.commit_projection(),
            diagnostics: DiagnosticCounts { errors, warnings },
            project_diagnostics: DiagnosticCounts {
                errors: proj_errors,
                warnings: proj_warnings,
            },
            problems_current: self.problems_projection(false),
            problems_project: self.problems_projection(true),
            close: self
                .pending_close_report()
                .map(|report| CloseView::from_report(report, unsavable)),
        }
    }

    /// Applies live Git badges and windows Explorer rows so the selected row stays visible.
    fn explorer_projection(
        &self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
    ) -> Vec<crate::explorer::ExplorerRow> {
        if !self.explorer.is_mounted() || drawer == DrawerMode::FullBody {
            return Vec::new();
        }
        let mut rows = self.explorer.snapshot().rows;
        for row in &mut rows {
            if let Some(status) = self.git.status_for(&row.path) {
                row.status = status;
                row.badge = status.badge_text();
            }
        }
        let visible_rows = explorer_visible_rows(viewport_height, drawer, diff_toolbar);
        let overscan = 4_usize;
        if rows.len() <= visible_rows || visible_rows == 0 {
            rows.truncate(visible_rows.saturating_add(overscan));
            return rows;
        }
        if let Some(selected_idx) = rows.iter().position(|row| row.selected)
            && selected_idx >= visible_rows
        {
            let start = selected_idx
                .saturating_add(1)
                .saturating_sub(visible_rows)
                .min(rows.len().saturating_sub(visible_rows));
            return rows
                .into_iter()
                .skip(start)
                .take(visible_rows.saturating_add(overscan))
                .collect();
        }
        rows.truncate(visible_rows.saturating_add(overscan));
        rows
    }

    /// Projects only the bounded search rows that can be consumed by the native panel.
    fn search_projection(&self) -> SearchView {
        let metadata = self.search.metadata();
        SearchView {
            state: self.search.state(),
            hits: self
                .search
                .hits()
                .iter()
                .take(256)
                .map(|hit| SearchHitView {
                    path: hit.path.clone(),
                    line: hit.line,
                    column: hit.column,
                    matched_text: hit.matched_text.clone(),
                })
                .collect(),
            files_scanned: metadata.files_scanned,
            truncated: metadata.truncated,
        }
    }

    /// Projects live local declarations rather than duplicating a hard-coded outline.
    fn outline_projection(&self) -> Vec<OutlineRow> {
        self.editor.symbols().map_or_else(Vec::new, |symbols| {
            symbols
                .declarations()
                .iter()
                .take(256)
                .map(|declaration| OutlineRow {
                    name: declaration.name().to_string(),
                    kind: symbol_kind_label(declaration.kind()),
                    line: declaration.line().saturating_add(1),
                })
                .collect()
        })
    }

    /// Retains live Git paths for the minimal Wave 4 Commit shell.
    fn commit_projection(&self) -> Vec<CommitFileView> {
        self.git
            .changed_files()
            .iter()
            .take(512)
            .map(|file| CommitFileView {
                path: file.path.clone(),
                badge: file.badge(),
                status: file.status,
            })
            .collect()
    }

    /// Returns a useful non-sensitive terminal lifecycle label.
    fn terminal_projection(&self) -> String {
        self.terminal.status_label()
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
    let reserved = TOPBAR_HEIGHT_PX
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
        - TOPBAR_HEIGHT_PX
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
