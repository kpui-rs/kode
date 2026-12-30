// @author kongweiguang
#![deny(unsafe_code)]

//! Independent pure read-only regional builders taking `&KodeWorkbench`.
//!
//! Each builder reads only the data required for its visible/active region without polling
//! services, writing layout sizes, reading disk, running Git, or calling LSP.

use std::cell::RefCell;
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
        let row_height = f32::from(
            crate::workbench_app::shell_state::code_font_line_height_px(
                params.shell.settings.font_size,
            ),
        );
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
        let split_secondary = self.build_secondary_pane_view_with_row_height(
            params.viewport,
            params.drawer,
            params.diff_toolbar,
            row_height,
            &tabs_vec,
        );
        let editor_selection = view_state.selection_range();
        let find_state = &params.shell.w6.find_replace;
        let editor_find_matches = find_matches_for_lines(self, &editor_lines, find_state);
        let editor_active_find = (find_state.open && !find_state.query.is_empty())
            .then_some(editor_selection)
            .flatten();
        let diff = self.git_log.diff_projection().map(Arc::new);
        let max_shown_line = editor_lines.last().map_or(0, |line| line.number);
        EditorAreaView {
            tabs: Arc::from(tabs_vec),
            active_path,
            has_active_document: active.is_some(),
            editor_lines: Arc::from(editor_lines),
            sticky_headers: Arc::from(sticky_headers),
            editor_total_lines: active
                .map_or(0, |tab| tab.buffer().line_count().max(max_shown_line)),
            editor_display_rows: self.active_display_row_count(),
            folding: cached_folding_arc(self, active),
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
            outline: self.enclosing_outline_rows(self.cursor_line),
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

/// O(1) cache fingerprint proving whether a `FoldingMap` snapshot can share its `Arc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FoldingArcKey {
    view_id: u64,
    doc_id: u64,
    doc_gen: u64,
    doc_rev: u64,
    grammar_gen: u64,
    fold_rev: u64,
    phys_lines: u64,
    display_rows: u64,
    region_count: usize,
    edge_hash: u64,
}

#[derive(Clone, Debug)]
struct CachedFoldingArc {
    key: FoldingArcKey,
    arc: Arc<kode_editor::FoldingMap>,
}

thread_local! {
    static FOLDING_ARC_CACHE: RefCell<Vec<CachedFoldingArc>> = const { RefCell::new(Vec::new()) };
}

fn folding_edge_hash(map: &kode_editor::FoldingMap) -> u64 {
    let regions = map.regions();
    let mix = |h: u64, r: &kode_editor::FoldRegion| -> u64 {
        let mut v = h ^ r.start_line();
        v = v.wrapping_mul(0x0100_0000_01B3_u64);
        v ^= r.end_line();
        v = v.wrapping_mul(0x0100_0000_01B3_u64);
        v ^= u64::from(r.is_collapsed());
        v.wrapping_mul(0x0100_0000_01B3_u64)
    };
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    if let Some(first) = regions.first() {
        h = mix(h, first);
    }
    if let Some(last) = regions.last() {
        h = mix(h, last);
    }
    h
}

/// Shares `Arc<FoldingMap>` across frames with zero deep clone unless fold state changed.
fn cached_folding_arc(
    controller: &KodeWorkbench,
    active: Option<&crate::workbench_app::editor::DocumentTab>,
) -> Arc<kode_editor::FoldingMap> {
    let map = controller.editor.folding();
    let key = FoldingArcKey {
        view_id: controller.registry.active_view().map_or(0, kode_core::services::ViewId::raw),
        doc_id: active.map_or(0, |tab| tab.document_id().raw()),
        doc_gen: active.map_or(0, |tab| tab.buffer().source_generation().raw()),
        doc_rev: active.map_or(0, |tab| tab.buffer().revision().raw()),
        grammar_gen: controller.editor.grammar_generation(),
        fold_rev: map.revision(),
        phys_lines: map.physical_line_count(),
        display_rows: map.display_row_count(),
        region_count: map.regions().len(),
        edge_hash: folding_edge_hash(map),
    };
    if let Some(hit) = FOLDING_ARC_CACHE.with(|cell| {
        cell.borrow()
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| Arc::clone(&entry.arc))
    }) {
        return hit;
    }
    let arc = Arc::new(map.clone());
    FOLDING_ARC_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push(CachedFoldingArc {
            key,
            arc: Arc::clone(&arc),
        });
    });
    arc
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_area_view_reuses_folding_arc_without_deep_clone() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-dd05-fold-arc-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let mut src = String::new();
        for i in 0..200 {
            src.push_str(&format!("fn f_{i}() {{\n    let x = {i};\n}}\n"));
        }
        let _ = std::fs::write(dir.join("big.rs"), src);
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let _ = wb.open_file("big.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let shell = ShellState::default();
        let params = RegionFrameParams {
            viewport: Size::new(Px(1280.0), Px(720.0)),
            docks: SideDockVisibility { left: true, right: false },
            drawer: DrawerMode::Split,
            diff_toolbar: false,
            term_rows: 10,
            overlay_needs_folding: false,
            shell: &shell,
        };
        let first = wb.build_editor_area_view(&params);
        let second = wb.build_editor_area_view(&params);
        assert!(
            Arc::ptr_eq(&first.folding, &second.folding),
            "consecutive frames must share Arc<FoldingMap> without deep cloning"
        );
        drop(wb);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
