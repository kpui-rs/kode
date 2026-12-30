// @author kongweiguang

//! Bounded v7 workbench projections derived from actual viewport and drawer geometry.

use kode_buffer::LineEnding;
use kode_editor::SymbolKind;
#[cfg(test)]
use kpui::prelude::{Px, Size};

use super::super::super::editor::DocumentTab;
#[cfg(test)]
use super::super::super::model::{CloseView, DiagnosticCounts, WorkbenchView};
use super::super::super::model::{OutlineRow, SearchHitView, SearchView, encoding_label};
use super::super::super::shell_state::DrawerMode;
#[cfg(test)]
use super::super::super::syntax::language_label_with_override;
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

    /// Builds chrome from visible slices only; retained strictly for parity/acceptance tests.
    #[cfg(test)]
    pub(crate) fn view_for_viewport(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
    ) -> WorkbenchView {
        let default_scroll = crate::workbench_app::shell_state::PaneScrollOffsets::default();
        self.view_for_viewport_with_panes(viewport, drawer, &default_scroll)
    }

    /// Builds chrome with explicit per-pane viewport scroll offsets (tests only).
    #[cfg(test)]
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

    /// Builds chrome with an explicit terminal row budget (tests only).
    #[cfg(test)]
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
        let max_scroll = self.active_display_row_count().saturating_sub(1);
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
        let row_height = self.editor_row_height_px();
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
            .map(|report| CloseView::from_report(report, self.has_unsavable_dirty_for_close()));
        let max_shown_line = editor_lines.last().map_or(0, |line| line.number);
        WorkbenchView {
            title: self.workspace_title(),
            explorer_rows,
            explorer_total_rows,
            explorer_scroll_offset,
            explorer_intra_row_offset_px,
            editor_lines,
            sticky_headers,
            editor_total_lines: active
                .map_or(0, |tab| tab.buffer().line_count().max(max_shown_line)),
            editor_display_rows: self.active_display_row_count(),
            folding: self.editor.folding().clone(),
            editor_error,
            #[cfg(test)]
            editor_scroll_line: clamped_scroll_line,
            editor_scroll_col: view_state.scroll_col,
            tabs: build_tabs(&self.registry),
            breadcrumb: active_path.clone(),
            language: language_label_with_override(
                &active_path,
                active.and_then(|tab| self.editor.language_override(tab.document_id())),
            ),
            active_path,
            diff_path: self.git_log.diff_projection().map(|d| d.path),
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
            commit_entries: self.git.commit_entries_arc(),
            commit_folders: self.git.folder_summaries_arc(),
            branches: self.git.branches_arc(),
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

    /// Projects Git Log view data while reporting loading only while discovery is actually running.
    pub(crate) fn git_log_view_data(&self) -> crate::workbench_app::controller::GitLogViewData {
        let mut data = self.git_log.git_log_projection();
        if self.git_multi.scanning && !data.available {
            data.loading = true;
        }
        data
    }

    /// Applies live Git badges via generation-gated cache and slices only visible rows.
    pub(super) fn explorer_projection(
        &self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        scroll_offset: usize,
        filter: Option<&str>,
        anchor: Option<&crate::explorer::scroll_anchor::ExplorerScrollAnchor>,
    ) -> (Vec<crate::explorer::ExplorerRow>, usize, usize, f32) {
        if !self.explorer.is_mounted() {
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
    pub(super) fn search_projection(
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
    pub(super) fn outline_projection(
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

    /// Returns the innermost cached local Outline declaration enclosing 1-based `cursor_line`.
    ///
    /// Uses `O(log N)` binary search over source-ordered declarations with zero allocation beyond
    /// the single returned row, avoiding full-document outline scans on large files.
    pub(super) fn enclosing_outline_rows(&self, cursor_line: u64) -> Vec<OutlineRow> {
        let Some(symbols) = self.editor.symbols() else {
            return Vec::new();
        };
        let decls = symbols.declarations();
        let idx = decls.partition_point(|d| d.line().saturating_add(1) <= cursor_line);
        idx.checked_sub(1)
            .and_then(|pos| decls.get(pos))
            .map(|declaration| {
                vec![OutlineRow {
                    name: declaration.name().to_string(),
                    kind: symbol_kind_label(declaration.kind()),
                    line: declaration.line().saturating_add(1),
                }]
            })
            .unwrap_or_default()
    }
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
pub(super) fn active_encoding(active: Option<&DocumentTab>) -> &'static str {
    active.map_or("UTF-8", |tab| {
        let meta = tab.buffer().metadata();
        encoding_label(meta.encoding(), meta.has_bom())
    })
}

/// Maps the active buffer's line ending metadata to its status bar label.
pub(super) fn active_eol(active: Option<&DocumentTab>) -> &'static str {
    active.map_or("LF", |tab| match tab.buffer().metadata().line_ending() {
        LineEnding::Lf => "LF",
        LineEnding::CrLf => "CRLF",
        LineEnding::Cr => "CR",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enclosing_outline_rows_binary_search_matches_20k_declarations() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-w30-outline-bsearch-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let src: String = (0..4_000)
            .map(|i| {
                format!(
                    "pub fn item_{i:05}(x: u32) -> u32 {{\n    let y = x.wrapping_add({i});\n    y.wrapping_mul(3)\n}}\n\n"
                )
            })
            .collect();
        let _ = std::fs::write(dir.join("perf_20000.rs"), src);

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let _ = wb
            .open_file("perf_20000.rs")
            .unwrap_or_else(|e| panic!("open: {e}"));
        let _ = wb.flush_deferred_analysis();
        let symbols = wb.editor.symbols().unwrap_or_else(|| panic!("symbols"));
        assert!(symbols.declarations().len() >= 4_000);
        for probe in [1_u64, 3, 6, 5_000, 12_345, 19_999, 25_000] {
            let expected = symbols
                .declarations()
                .iter()
                .filter(|d| d.line().saturating_add(1) <= probe)
                .max_by_key(|d| d.line())
                .map(|d| (d.name().to_owned(), d.line().saturating_add(1)));
            let actual = wb
                .enclosing_outline_rows(probe)
                .into_iter()
                .next()
                .map(|row| (row.name, row.line));
            assert_eq!(actual, expected, "cursor_line={probe}");
        }
        // Repeated hover reads on a 20k-line document keep region versions and Explorer cache invariant.
        let _ = wb.explorer_total_rows("");
        let (base_hits, base_rebuilds) = wb.explorer_cache_stats();
        let shell = crate::workbench_app::shell_state::ShellState::default();
        let docks = crate::workbench_app::shell_state::SideDockVisibility {
            left: true,
            right: true,
        };
        let before = wb.region_versions(&shell, docks, DrawerMode::Split);
        for _ in 0..40 {
            let _ = wb.explorer_total_rows("");
            let _ = wb.with_explorer_projected_rows("", <[crate::explorer::ExplorerRow]>::len);
        }
        let after = wb.region_versions(&shell, docks, DrawerMode::Split);
        let (after_hits, after_rebuilds) = wb.explorer_cache_stats();
        assert_eq!(after, before);
        assert_eq!(after_rebuilds, base_rebuilds);
        assert_eq!(after_hits, base_hits + 80);
        drop(wb);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
