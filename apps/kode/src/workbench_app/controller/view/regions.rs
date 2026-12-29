// @author kongweiguang
#![deny(unsafe_code)]

//! Independent pure read-only regional builders taking `&KodeWorkbench`.
//!
//! Each builder reads only the data required for its visible/active region without polling
//! services, writing layout sizes, reading disk, running Git, or calling LSP.

use std::collections::BTreeMap;
use std::sync::Arc;

use kpui::prelude::{Px, Size};

use super::super::KodeWorkbench;
use super::projection::{active_encoding, active_eol};
use super::tabs::build_tabs;
use crate::workbench_app::input::FindReplaceState;
#[cfg(test)]
use crate::workbench_app::model::{RegionVersions, RegionalViews};
use crate::workbench_app::model::{DiagnosticCounts, EditorAreaView, LeftPanelView, StatusView, TopbarView};
use crate::workbench_app::shell_state::{DrawerMode, PanelId, ShellState, SideDockVisibility};
use crate::workbench_app::syntax::language_label_with_override;

/// Shared immutable parameters for building one frame's regional views.
#[derive(Clone, Copy)]
pub(crate) struct RegionFrameParams<'a> {
    pub(crate) viewport: Size<Px>,
    pub(crate) docks: SideDockVisibility,
    pub(crate) drawer: DrawerMode,
    pub(crate) diff_toolbar: bool,
    pub(crate) term_rows: usize,
    pub(crate) overlay_needs_folding: bool,
    pub(crate) shell: &'a ShellState,
}

impl KodeWorkbench {
    /// Builds `TopbarView` using O(1) `Arc` sharing for the branch list.
    pub(crate) fn build_topbar_view(&self) -> TopbarView {
        TopbarView {
            title: self.workspace_title(),
            branch: self.git.branch().to_string(),
            branches: self.git.branches_arc(),
            repo_op_state: self.git.repo_op_state(),
            version: self.topbar_version(),
        }
    }

    /// Builds `LeftPanelView`, skipping all subsystems when hidden or inactive.
    #[allow(clippy::too_many_lines, reason = "Flat active-panel projection for the left dock")]
    pub(crate) fn build_left_panel_view(&self, params: &RegionFrameParams<'_>) -> LeftPanelView {
        let visible = params.docks.left;
        let active_panel = params.shell.left.active;
        let version = self.left_panel_version(params.shell, visible);
        let has_commit_changes = !self.git.commit_entries().is_empty();
        if !visible {
            return LeftPanelView {
                visible: false,
                active_panel,
                explorer_rows: Arc::from(Vec::new()),
                explorer_total_rows: 0,
                explorer_scroll_offset: 0,
                explorer_intra_row_offset_px: 0.0,
                commit_entries: Arc::from(Vec::new()),
                commit_folders: Arc::new(BTreeMap::new()),
                has_commit_changes,
                search: None,
                outline: Arc::from(Vec::new()),
                outline_total: 0,
                dock_tool: None,
                version,
            };
        }
        let mut explorer_rows = Arc::from(Vec::new());
        let mut explorer_total_rows = 0;
        let mut explorer_scroll_offset = 0;
        let mut explorer_intra_row_offset_px = 0.0;
        let mut commit_entries = Arc::from(Vec::new());
        let mut commit_folders = Arc::new(BTreeMap::new());
        let mut search = None;
        let mut outline = Arc::from(Vec::new());
        let mut outline_total = 0;
        let mut dock_tool = None;
        match active_panel {
            PanelId::Project => {
                #[cfg(test)]
                self.region_build_counters.bump_explorer();
                let filter = params
                    .shell
                    .w6
                    .explorer_filter_open
                    .then_some(params.shell.w6.active_explorer_filter());
                let (rows, total, offset, intra) = self.explorer_projection(
                    params.viewport.height.0,
                    params.drawer,
                    params.diff_toolbar,
                    params.shell.w6.scroll.explorer,
                    filter,
                    Some(&params.shell.w6.explorer_scroll_anchor),
                );
                explorer_rows = Arc::from(rows);
                explorer_total_rows = total;
                explorer_scroll_offset = offset;
                explorer_intra_row_offset_px = intra;
                // Explorer dirty-folder dots share the immutable Git Arc handles at O(1) cost.
                commit_entries = self.git.commit_entries_arc();
                commit_folders = self.git.folder_summaries_arc();
            }
            PanelId::Commit => {
                commit_entries = self.git.commit_entries_arc();
                commit_folders = self.git.folder_summaries_arc();
            }
            PanelId::Search => {
                #[cfg(test)]
                self.region_build_counters.bump_search();
                search = Some(self.search_projection(
                    params.viewport.height.0,
                    params.drawer,
                    params.diff_toolbar,
                    params.shell.w6.scroll.search,
                ));
            }
            PanelId::Outline => {
                #[cfg(test)]
                self.region_build_counters.bump_outline();
                let (rows, total) = self.outline_projection(
                    params.viewport.height.0,
                    params.drawer,
                    params.diff_toolbar,
                    params.shell.w6.scroll.outline,
                );
                outline = Arc::from(rows);
                outline_total = total;
            }
            other => {
                dock_tool = self.build_docked_tool_view(other, params);
            }
        }
        LeftPanelView {
            visible: true,
            active_panel,
            explorer_rows,
            explorer_total_rows,
            explorer_scroll_offset,
            explorer_intra_row_offset_px,
            commit_entries,
            commit_folders,
            has_commit_changes,
            search,
            outline,
            outline_total,
            dock_tool,
            version,
        }
    }

    /// Builds `EditorAreaView` without touching explorer, terminal, git log, search, or outline.
    pub(crate) fn build_editor_area_view(&self, params: &RegionFrameParams<'_>) -> EditorAreaView {
        #[cfg(test)]
        self.region_build_counters.bump_editor();
        let active = self.active_tab();
        let active_path = active
            .map(|tab| tab.display_path().to_string())
            .unwrap_or_default();
        let view_state = self.active_view_state();
        let max_scroll = self.active_display_row_count().saturating_sub(1);
        let clamped_scroll_line = view_state.scroll_line.min(max_scroll);
        let font_size = crate::theme::metrics::CODE_FONT;
        let row_height = crate::theme::metrics::code_line_height_px(font_size);
        let visible_lines = self.pane_heights.editor_visible_lines_with_row_height(
            params.viewport.height.0,
            params.drawer,
            params.diff_toolbar,
            row_height,
        );
        let (editor_lines, editor_error, sticky_headers, _selected_chars) = self
            .project_editor_slice(
                active,
                &active_path,
                clamped_scroll_line,
                visible_lines,
                &view_state,
                params.viewport.width.0,
            );
        let tabs_vec = build_tabs(&self.registry);
        let split_secondary = self.build_secondary_pane_view(
            params.viewport,
            params.drawer,
            params.diff_toolbar,
            &tabs_vec,
        );
        let editor_selection = view_state.selection_range();
        let find_state = &params.shell.w6.find_replace;
        let editor_find_matches = find_matches_for_lines(self, &editor_lines, find_state);
        let editor_active_find = (find_state.open && !find_state.query.is_empty())
            .then_some(editor_selection)
            .flatten();
        let diff = self.git_log.diff_projection().map(Arc::new);
        EditorAreaView {
            tabs: Arc::from(tabs_vec),
            active_path,
            has_active_document: active.is_some(),
            editor_lines: Arc::from(editor_lines),
            sticky_headers: Arc::from(sticky_headers),
            editor_total_lines: active.map_or(0, |tab| tab.buffer().line_count()),
            editor_display_rows: self.active_display_row_count(),
            folding: Arc::new(self.editor.folding().clone()),
            editor_error,
            editor_scroll_line: clamped_scroll_line,
            editor_scroll_col: view_state.scroll_col,
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            editor_selection,
            editor_bracket_pair: self.matching_bracket_for_active(),
            editor_find_matches,
            editor_active_find,
            preview_label: self.preview.active_label(),
            preview_tab_label: self
                .preview
                .source_path()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .map(str::to_owned),
            preview_snapshot: self.preview_snapshot(),
            diff,
            diff_toolbar: params.diff_toolbar,
            split_secondary,
            recent_workspaces: self.explorer_ops().recent().entries_arc(),
            workspace_root: self.workspace_root_str(),
            pane_heights: self.pane_heights,
            version: self.editor_area_version(),
        }
    }

    /// Builds `StatusView` from active document metadata, diagnostics, and Vim state.
    pub(crate) fn build_status_view(&self) -> StatusView {
        let active = self.active_tab();
        let active_path = active
            .map(|tab| tab.display_path().to_string())
            .unwrap_or_default();
        let view_state = self.active_view_state();
        let selected_chars = active
            .zip(view_state.selection_range())
            .map_or(0, |(tab, (a, b))| {
                if a == b {
                    return 0;
                }
                let (lo, hi) = (a.min(b), a.max(b));
                tab.buffer()
                    .read_range(kode_buffer::ByteOffset(lo), kode_buffer::ByteOffset(hi))
                    .map_or(0, |bytes| {
                        String::from_utf8_lossy(&bytes).chars().count()
                    })
            });
        let (errors, warnings) = self.lsp.diagnostic_counts();
        let diff_path = self.git_log.diff_projection().map(|diff| diff.path);
        let language_override =
            active.and_then(|tab| self.editor.language_override(tab.document_id()));
        StatusView {
            breadcrumb: active_path.clone(),
            language: language_label_with_override(&active_path, language_override),
            active_path,
            diff_path,
            has_active_document: active.is_some(),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            selected_chars,
            encoding: active_encoding(active),
            eol: active_eol(active),
            vim_badge: self.editor.vim_badge_label(),
            vim_pending: self.editor.vim_pending_seq(),
            vim_ex_line: self.editor.vim_ex_line(),
            diagnostics: DiagnosticCounts { errors, warnings },
            service_error: self.oldest_service_error().map(str::to_string),
            version: self.status_version(),
        }
    }

    /// Assembles all seven independent regional views from pure `&self` reads.
    #[cfg(test)]
    pub(crate) fn build_regional_views(&self, params: &RegionFrameParams<'_>) -> RegionalViews {
        let topbar = self.build_topbar_view();
        let left = self.build_left_panel_view(params);
        let editor = self.build_editor_area_view(params);
        let bottom = self.build_bottom_panel_view(params);
        let right = self.build_right_panel_view(params);
        let status = self.build_status_view();
        let overlay = self.build_overlay_view(params, Some(&editor.tabs));
        let versions = RegionVersions {
            topbar: topbar.version,
            left: left.version,
            editor: editor.version,
            bottom: bottom.version,
            right: right.version,
            status: status.version,
            overlay: overlay.version,
        };
        RegionalViews {
            topbar,
            left,
            editor,
            bottom,
            right,
            status,
            overlay,
            versions,
        }
    }
}

/// Computes bounded visible Find match byte ranges for highlight projection.
fn find_matches_for_lines(
    controller: &KodeWorkbench,
    lines: &[crate::workbench_app::model::EditorLineView],
    find_state: &FindReplaceState,
) -> Vec<(u64, u64)> {
    if !find_state.open || find_state.query.is_empty() {
        return Vec::new();
    }
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return Vec::new();
    };
    let start = controller
        .line_byte_range_for_view(first.number)
        .map_or(0, |(s, _)| s);
    let end = controller
        .line_byte_range_for_view(last.number)
        .map_or(0, |(_, e)| e);
    controller
        .visible_find_matches_with_flags(
            &find_state.query,
            find_state.option_bits(),
            (start, end),
            512,
        )
        .unwrap_or_default()
}
