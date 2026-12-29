// @author kongweiguang
#![deny(unsafe_code)]

//! Display-row-aware visible editor line projection.
//!
//! Slicing, sticky headers, and selection counts are produced from the active view's
//! `FoldingMap` so a collapsed block never leaves a blank tail: the viewport is filled with the
//! following visible lines and stays consistent with the scroll/hit-test mapping.

use kode_buffer::ByteOffset;

use super::super::super::editor::DocumentTab;
use super::super::super::model::{EditorLineView, StickyHeaderView, SyntaxSpanView};
use super::super::super::syntax::{LineWindow, visible_editor_lines_window_with_spans};
use super::super::KodeWorkbench;
use super::super::cursor::ViewCursorState;

impl KodeWorkbench {
    /// Projects visible editor lines, sticky headers, and selection char count together.
    #[allow(
        clippy::too_many_lines,
        reason = "One pass over display rows collapses contiguous runs, reads them, and shares sticky/paint data"
    )]
    pub(super) fn project_editor_slice(
        &self,
        active: Option<&DocumentTab>,
        active_path: &str,
        start_line: u64,
        max_lines: u64,
        view_state: &ViewCursorState,
        viewport_width: f32,
    ) -> (
        Vec<EditorLineView>,
        Option<String>,
        Vec<StickyHeaderView>,
        usize,
    ) {
        let max_cols = approx_visible_cols(viewport_width);
        let start_col = view_state.scroll_col;
        let cursor_offset = active.map(|_| view_state.offset);
        let folding = self.editor.folding();
        let total_display = folding.display_row_count();
        let mut lines_out: Vec<EditorLineView> = Vec::new();
        let mut first_error: Option<String> = None;
        let mut top_physical = start_line;
        if total_display == 0 || max_lines == 0 {
            // No fold projection yet: read the legacy contiguous physical window.
            let window = LineWindow {
                start_line,
                max_lines,
                start_col,
                max_cols,
                cursor_offset,
            };
            let cached = active.and_then(|tab| {
                self.editor.syntax_spans_for_window(
                    tab.document_id(),
                    tab.buffer(),
                    active_path,
                    window,
                )
            });
            let lang_override = active.and_then(|tab| self.editor.language_override(tab.document_id()));
            let (lines, error) =
                editor_projection(active, active_path, lang_override, window, cached.as_deref());
            lines_out = lines;
            first_error = error;
        } else {
            let top_row = start_line.min(total_display.saturating_sub(1));
            top_physical = folding.physical_line(top_row).unwrap_or(top_row);
            let mut doc_lines: Vec<u64> = Vec::new();
            let mut row = top_row;
            while row < total_display && (doc_lines.len() as u64) < max_lines {
                if let Some(physical) = folding.physical_line(row) {
                    doc_lines.push(physical);
                }
                row = row.saturating_add(1);
            }
            let mut idx = 0_usize;
            while idx < doc_lines.len() {
                let run_start = doc_lines[idx];
                let mut run_len = 1_u64;
                while idx + (run_len as usize) < doc_lines.len()
                    && doc_lines[idx + (run_len as usize)] == run_start.saturating_add(run_len)
                {
                    run_len = run_len.saturating_add(1);
                }
                let window = LineWindow {
                    start_line: run_start,
                    max_lines: run_len,
                    start_col,
                    max_cols,
                    cursor_offset,
                };
                let cached = active.and_then(|tab| {
                    self.editor.syntax_spans_for_window(
                        tab.document_id(),
                        tab.buffer(),
                        active_path,
                        window,
                    )
                });
                let lang_override =
                    active.and_then(|tab| self.editor.language_override(tab.document_id()));
                let (lines, error) = editor_projection(
                    active,
                    active_path,
                    lang_override,
                    window,
                    cached.as_deref(),
                );
                if first_error.is_none() {
                    first_error = error;
                }
                lines_out.extend(lines);
                idx += run_len as usize;
            }
        }
        let sticky = active.map_or_else(Vec::new, |tab| {
            crate::workbench_app::emit::editor::sticky_scroll::compute_sticky_headers(
                tab.buffer(),
                active_path,
                folding,
                top_physical.saturating_add(1),
                max_lines as usize,
            )
        });
        let selected = compute_selected_chars(active, view_state.selection_range());
        (lines_out, first_error, sticky, selected)
    }
}

/// Reads the active visible line slice and contains failures as recoverable editor feedback.
fn editor_projection(
    active: Option<&DocumentTab>,
    path: &str,
    language_override: Option<kode_editor::LanguageResolution>,
    window: LineWindow,
    cached: Option<&[Option<Vec<SyntaxSpanView>>]>,
) -> (Vec<EditorLineView>, Option<String>) {
    if window.max_lines == 0 {
        return (Vec::new(), None);
    }
    let Some(tab) = active else {
        return (Vec::new(), None);
    };
    match visible_editor_lines_window_with_spans(
        tab.buffer(),
        path,
        language_override,
        window,
        cached,
    ) {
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
        .read_range(ByteOffset(start), ByteOffset(end))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map_or(span as usize, |text| text.chars().count())
}
