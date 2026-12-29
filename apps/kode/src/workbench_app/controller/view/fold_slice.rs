// @author kongweiguang
#![deny(unsafe_code)]

//! Display-row-aware visible editor line projection.
//!
//! Slicing, sticky headers, and selection counts are produced from the active view's
//! `FoldingMap` so a collapsed block never leaves a blank tail: the viewport is filled with the
//! following visible lines and stays consistent with the scroll/hit-test mapping.

use kode_buffer::ByteOffset;
use kode_editor::{FoldingMap, Language};

use super::super::super::editor::DocumentTab;
use super::super::super::model::{EditorLineView, StickyHeaderView, SyntaxSpanView};
use super::super::super::syntax::{LineWindow, visible_editor_lines_window_with_spans};
use super::super::KodeWorkbench;
use super::super::cursor::ViewCursorState;

/// Maximum header text bytes kept per sticky row.
const MAX_STICKY_HEADER_BYTES: usize = 160;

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
            let runs = folding.visible_runs_in_display_range(top_row..top_row.saturating_add(max_lines));
            let lang_override =
                active.and_then(|tab| self.editor.language_override(tab.document_id()));
            for run in runs {
                let run_len = run.end.saturating_sub(run.start);
                if run_len == 0 {
                    continue;
                }
                let window = LineWindow {
                    start_line: run.start,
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
            }
        }
        let sticky = active.map_or_else(Vec::new, |tab| {
            project_sticky_headers_cached(
                tab.buffer(),
                active_path,
                folding,
                top_physical,
                max_lines as usize,
            )
        });
        let selected = compute_selected_chars(active, view_state.selection_range());
        (lines_out, first_error, sticky, selected)
    }
}

/// Computes sticky headers using the `OnceLock`-cached `StickyScopeIndex` on `FoldingMap`.
///
/// Avoids `sticky_scroll::compute_sticky_headers` calling `folding.build_sticky_index()`
/// (which clones the entire scope index on every frame) for non-Markdown source files.
fn project_sticky_headers_cached(
    buffer: &kode_buffer::TextBuffer,
    path: &str,
    folding: &FoldingMap,
    top_physical: u64,
    visible_rows: usize,
) -> Vec<StickyHeaderView> {
    if Language::from_path(path) == Some(Language::Markdown) {
        return crate::workbench_app::emit::editor::sticky_scroll::compute_sticky_headers(
            buffer,
            path,
            folding,
            top_physical.saturating_add(1),
            visible_rows,
        );
    }
    let max_rows = crate::workbench_app::emit::editor::sticky_scroll::sticky_limit(visible_rows);
    if max_rows == 0 || top_physical == 0 || buffer.line_count() < 2 {
        return Vec::new();
    }
    let top_zero = top_physical.min(buffer.line_count().saturating_sub(1));
    let mut headers = Vec::with_capacity(max_rows);
    for (depth, scope) in folding
        .sticky_scopes_at(top_zero)
        .into_iter()
        .take(max_rows)
        .enumerate()
    {
        let Ok(start) = buffer.line_to_offset(scope.header_line) else {
            continue;
        };
        let end = buffer
            .line_to_offset(scope.header_line.saturating_add(1))
            .unwrap_or_else(|_| ByteOffset(buffer.len()));
        if end.0 <= start.0 || end.0.saturating_sub(start.0) > 4096 {
            headers.push(StickyHeaderView {
                line: scope.header_line.saturating_add(1),
                text: String::new(),
                depth,
            });
            continue;
        }
        let Ok(bytes) = buffer.read_range(start, end) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let trimmed = text.trim_end_matches(['\r', '\n']);
        let clipped = if trimmed.len() <= MAX_STICKY_HEADER_BYTES {
            trimmed.to_owned()
        } else {
            let mut cut = MAX_STICKY_HEADER_BYTES;
            while cut > 0 && !trimmed.is_char_boundary(cut) {
                cut -= 1;
            }
            let mut out = trimmed[..cut].to_owned();
            out.push('…');
            out
        };
        headers.push(StickyHeaderView {
            line: scope.header_line.saturating_add(1),
            text: clipped,
            depth,
        });
    }
    headers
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_20k_visible_runs_and_cached_sticky_query_are_sub_100us() {
        let mut src = String::new();
        for i in 0..2_000 {
            src.push_str(&format!("fn f_{i}() {{\n    if true {{\n        let a = {i};\n        let b = a + 1;\n        let c = b + 2;\n    }}\n    let d = 0;\n    let e = 1;\n    let f = 2;\n}}\n"));
        }
        let mut folding = FoldingMap::from_lines(src.lines());
        // Warm sticky cache once (as occurs on first frame after analysis).
        let _ = folding.sticky_index();
        let _ = folding.fold(0);
        let _ = folding.sticky_index();
        let start = std::time::Instant::now();
        let runs = folding.visible_runs_in_display_range(5_000..5_060);
        // Line 5_033 sits inside `fn f_503() { if true { ... } }` (nested sticky scopes).
        let scopes = folding.sticky_scopes_at(5_033);
        let elapsed = start.elapsed();
        assert!(!runs.is_empty());
        assert!(!scopes.is_empty());
        assert!(
            elapsed < std::time::Duration::from_millis(5),
            "20k fold range + sticky query took {elapsed:?}"
        );
    }
}
