// @author kongweiguang
#![deny(unsafe_code)]

//! Independent per-pane view slice projection preventing cross-pane bleed from `active_view()`.

use std::sync::Arc;

use kode_core::services::ViewId;
use kode_editor::FoldingMap;

use super::KodeWorkbench;
use crate::workbench_app::model::{EditorLineView, TabView};
use crate::workbench_app::syntax::{LineWindow, visible_editor_lines_window_with_spans};

/// Complete independent view projection rendered inside a single editor pane.
///
/// Built strictly from that pane's own `active_view` so focusing another pane never overwrites
/// lines, path, cursor, scroll offset, selection, or fold state of inactive panes.
#[derive(Clone, Debug)]
pub(crate) struct PaneViewSlice {
    pub(crate) tabs: Vec<TabView>,
    pub(crate) active_path: String,
    pub(crate) lines: Vec<EditorLineView>,
    pub(crate) total_lines: u64,
    pub(crate) display_rows: u64,
    pub(crate) scroll_line: u64,
    pub(crate) scroll_col: usize,
    pub(crate) cursor_line: u64,
    pub(crate) has_doc: bool,
    pub(crate) error: Option<String>,
    pub(crate) selection: Option<(u64, u64)>,
    pub(crate) folding: Option<Arc<FoldingMap>>,
    pub(crate) doc_rev: u64,
}

impl Default for PaneViewSlice {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active_path: String::new(),
            lines: Vec::new(),
            total_lines: 0,
            display_rows: 0,
            scroll_line: 0,
            scroll_col: 0,
            cursor_line: 1,
            has_doc: false,
            error: None,
            selection: None,
            folding: None,
            doc_rev: 0,
        }
    }
}

/// Projects one pane exclusively from its own `tab_order` and `active_view`.
///
/// Never reads `registry.active_view()` or `wb.cursor_line`, guaranteeing complete isolation
/// between focused and unfocused panes even when they display different files or different
/// scroll positions of the same shared buffer.
pub(super) fn project_pane_view_slice(
    wb: &KodeWorkbench,
    tab_order: &[ViewId],
    active_view: Option<ViewId>,
    all_tabs: &[TabView],
    max_lines: u64,
    max_cols: usize,
) -> PaneViewSlice {
    let mut tabs: Vec<TabView> = tab_order
        .iter()
        .filter_map(|vid| {
            let mut tab = all_tabs.iter().find(|t| t.view_id == *vid)?.clone();
            // Reset to clean basename and disambiguate strictly within this pane so the same file
            // open side by side renders cleanly as `alpha.rs` in both panes without ` · 2`.
            tab.label = super::super::view::tabs::file_label(&tab.path).to_owned();
            tab.active = Some(*vid) == active_view;
            Some(tab)
        })
        .collect();
    super::super::view::tabs::disambiguate_labels(&mut tabs);
    let Some(vid) = active_view else {
        return PaneViewSlice {
            tabs,
            ..PaneViewSlice::default()
        };
    };
    let Some(view_entry) = wb.registry.view(vid) else {
        return PaneViewSlice {
            tabs,
            ..PaneViewSlice::default()
        };
    };
    let Some(doc) = wb.registry.document(view_entry.document_id()) else {
        return PaneViewSlice {
            tabs,
            ..PaneViewSlice::default()
        };
    };
    let vstate = wb.view_states.get(&vid).copied().unwrap_or_default();
    let folding_ref = wb.editor.folding_for_view(vid);
    let physical_total = doc.buffer().line_count();
    let total_display = folding_ref.map_or(physical_total, |map| {
        let rows = map.display_row_count();
        if rows == 0 { physical_total } else { rows }
    });
    let start_row = vstate.scroll_line.min(total_display.saturating_sub(1));
    let doc_lines = collect_visible_doc_lines(folding_ref, physical_total, total_display, start_row, max_lines);
    let path = doc.display_path().to_owned();
    let (lines, err) = fetch_doc_line_runs(wb, doc, &path, &doc_lines, &vstate, max_cols);
    let cursor_line = doc
        .buffer()
        .offset_to_line_col(kode_buffer::ByteOffset(vstate.offset))
        .map_or(1, |p| p.line.saturating_add(1));
    PaneViewSlice {
        tabs,
        active_path: path,
        lines,
        total_lines: physical_total,
        display_rows: total_display,
        scroll_line: start_row,
        scroll_col: vstate.scroll_col,
        cursor_line,
        has_doc: true,
        error: err,
        selection: vstate.selection_range(),
        folding: folding_ref.cloned().map(Arc::new),
        doc_rev: doc.buffer().revision().raw(),
    }
}

fn collect_visible_doc_lines(
    folding_ref: Option<&FoldingMap>,
    physical_total: u64,
    total_display: u64,
    start_row: u64,
    max_lines: u64,
) -> Vec<u64> {
    let mut doc_lines = Vec::new();
    match folding_ref {
        Some(map) => {
            let mut row = start_row;
            while row < total_display && (doc_lines.len() as u64) < max_lines {
                if let Some(physical) = map.physical_line(row) {
                    doc_lines.push(physical);
                }
                row = row.saturating_add(1);
            }
        }
        None => {
            let end = physical_total.min(start_row.saturating_add(max_lines));
            doc_lines.extend(start_row..end);
        }
    }
    doc_lines
}

fn fetch_doc_line_runs(
    wb: &KodeWorkbench,
    doc: &kode_core::services::DocumentEntry,
    path: &str,
    doc_lines: &[u64],
    vstate: &crate::workbench_app::controller::ViewCursorState,
    max_cols: usize,
) -> (Vec<EditorLineView>, Option<String>) {
    let mut lines = Vec::new();
    let mut err = None;
    let mut idx = 0_usize;
    while idx < doc_lines.len() {
        let run_start = doc_lines[idx];
        let mut run_len = 1_u64;
        while idx + (run_len as usize) < doc_lines.len()
            && doc_lines[idx + (run_len as usize)] == run_start.saturating_add(run_len)
        {
            run_len = run_len.saturating_add(1);
        }
        let win = LineWindow {
            start_line: run_start,
            max_lines: run_len,
            start_col: vstate.scroll_col,
            max_cols: max_cols.max(60),
            cursor_offset: Some(vstate.offset),
        };
        let cached = wb
            .editor
            .syntax_spans_for_window(doc.document_id(), doc.buffer(), path, win);
        match visible_editor_lines_window_with_spans(
            doc.buffer(),
            path,
            wb.editor.language_override(doc.document_id()),
            win,
            cached.as_deref(),
        ) {
            Ok(mut seg) => lines.append(&mut seg),
            Err(e) if err.is_none() => err = Some(e),
            Err(_) => {}
        }
        idx += run_len as usize;
    }
    (lines, err)
}
