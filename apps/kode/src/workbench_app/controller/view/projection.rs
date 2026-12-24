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
use super::super::super::shell_state::DrawerMode;
use super::super::super::syntax::{language_label, visible_editor_lines};
use super::super::KodeWorkbench;
use super::tabs::build_tabs;

impl KodeWorkbench {
    /// Preserves the Wave 3 default snapshot used by existing acceptance consumers.
    pub(crate) fn view(&mut self) -> WorkbenchView {
        self.view_for_viewport(Size::new(Px(1440.0), Px(900.0)), DrawerMode::Hidden)
    }

    /// Builds chrome from visible slices only; no whole-document read is needed for emission.
    pub(crate) fn view_for_viewport(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
    ) -> WorkbenchView {
        let active_path = self
            .active_tab()
            .map(|tab| tab.display_path().to_string())
            .unwrap_or_default();
        let active = self.active_tab();
        let line_budget = editor_line_budget(viewport.height.0, drawer);
        let (editor_lines, editor_error) = editor_projection(active, &active_path, line_budget);
        let (errors, warnings) = self.lsp.diagnostic_counts();
        WorkbenchView {
            title: self
                .root
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .unwrap_or("workspace")
                .to_string(),
            explorer_rows: self.explorer_projection(viewport.height.0),
            editor_lines,
            editor_error,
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
            terminal_label: self.terminal_projection(),
            search: self.search_projection(),
            outline: self.outline_projection(),
            commit_files: self.commit_projection(),
            diagnostics: DiagnosticCounts { errors, warnings },
            close: self.pending_close_report().map(CloseView::from_report),
        }
    }

    /// Applies live Git badges to a bounded visible Explorer slice.
    fn explorer_projection(&self, viewport_height: f32) -> Vec<crate::explorer::ExplorerRow> {
        if !self.explorer.is_mounted() {
            return Vec::new();
        }
        let mut rows = self.explorer.snapshot().rows;
        for row in &mut rows {
            if let Some(status) = self.git.status_for(&row.path) {
                row.status = status;
                row.badge = status.badge_text();
            }
        }
        rows.truncate(explorer_row_budget(viewport_height));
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
        self.terminal.state.as_ref().map_or_else(
            || "Terminal session ready".to_string(),
            |state| {
                if state.meta().is_some() {
                    "Terminal session running".to_string()
                } else {
                    "Terminal session starting".to_string()
                }
            },
        )
    }
}

/// Reads the active visible line slice and contains failures as recoverable editor feedback.
fn editor_projection(
    active: Option<&DocumentTab>,
    path: &str,
    line_budget: u64,
) -> (Vec<EditorLineView>, Option<String>) {
    if line_budget == 0 {
        return (Vec::new(), None);
    }
    let Some(tab) = active else {
        return (Vec::new(), None);
    };
    match visible_editor_lines(tab.buffer(), path, line_budget) {
        Ok(lines) => (lines, None),
        Err(error) => (Vec::new(), Some(error)),
    }
}

/// Computes vertical editor realization from the actual upper-row height plus two overscan rows.
fn editor_line_budget(viewport_height: f32, drawer: DrawerMode) -> u64 {
    if drawer == DrawerMode::FullBody || !viewport_height.is_finite() {
        return 0;
    }
    let bottom_height = if drawer == DrawerMode::Split {
        274.0
    } else {
        0.0
    };
    let available = (viewport_height - 40.0 - 26.0 - 34.0 - 16.0 - bottom_height).max(0.0);
    (available / 22.0).ceil().max(0.0) as u64 + 2
}

/// Computes the visible Explorer slice from the same logical viewport.
fn explorer_row_budget(viewport_height: f32) -> usize {
    if !viewport_height.is_finite() {
        return 0;
    }
    let available = (viewport_height - 40.0 - 26.0 - 32.0 - 16.0).max(0.0);
    usize::try_from((available / 24.0).ceil().max(0.0) as u64)
        .unwrap_or(0)
        .saturating_add(4)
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
