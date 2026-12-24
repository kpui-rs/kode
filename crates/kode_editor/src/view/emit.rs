// @author kongweiguang

//! Single-pass slot emission for visible folded and soft-wrapped editor rows.

use super::{EditorProps, EditorState, VisualPosition};
use crate::HighlightSpan;
use kpui::kernel::{ReadCtx, SlotWriter};
use kpui::prelude::RowSource;
use kpui::types::{DocPx, NodeKey, Revision, StyleId};

/// Emits the viewport plus configured overscan while keeping off-screen text unmaterialized.
pub(super) fn emit_view(
    state: &EditorState,
    props: &EditorProps,
    _cx: &ReadCtx,
    ui: &mut SlotWriter,
) {
    let Some(index) = state.index.as_ref() else {
        return;
    };
    let row_count = index.row_count();
    if row_count == 0 {
        return;
    }
    let first_row = index
        .row_at_offset(state.scroll_top)
        .map_or(0, |(row, _)| row);
    let viewport_rows =
        (props.viewport_height_px.max(0.0) / props.line_height_px.max(1.0)).ceil() as u64;
    let overscan = u64::from(props.overscan_rows);
    let start = first_row.saturating_sub(overscan);
    let end = first_row
        .saturating_add(viewport_rows)
        .saturating_add(overscan)
        .min(row_count);
    let row_source = state.projection.row_source_for_document(
        &props.document,
        Revision(props.document.revision().raw()),
        DocPx(f64::from(props.line_height_px)),
    );
    for visual_row in start..end {
        let Some(position) = state.projection.position(visual_row) else {
            continue;
        };
        let columns = state.wrap_mode.columns();
        let window_offset = if let Some(columns) = columns {
            let Some(offset) = state.projection.wrap_start_byte(
                &props.document,
                position.physical_line,
                position.wrap_segment,
                u64::from(columns),
            ) else {
                continue;
            };
            offset
        } else {
            let display_column =
                (state.horizontal_scroll_px.0 / f64::from(props.column_width_px)).max(0.0) as u64;
            let line_start = props
                .document
                .line_range(position.physical_line)
                .map(|range| range.0)
                .unwrap_or_default();
            super::geometry::byte_at_display_column(
                &props.document,
                position.physical_line,
                display_column,
            )
            .map_or(0, |byte| byte.0.saturating_sub(line_start.0))
        };
        let window_bytes = crate::MAX_LINE_SLICE_BYTES;
        let Ok(window) =
            props
                .document
                .read_line_window(position.physical_line, window_offset, window_bytes)
        else {
            continue;
        };
        let Some(row_key) = row_source.key_at(visual_row) else {
            continue;
        };
        ui.begin_row(row_key, StyleId::DEFAULT);
        let fold = fold_glyph(state, position.physical_line);
        let git = git_glyph(props, position.physical_line);
        let line_label = if position.wrap_segment == 0 {
            (position.physical_line + 1).to_string()
        } else {
            String::new()
        };
        let gutter = format!("{line_label:>6} {fold}{git}");
        ui.text(NodeKey::from_str("kode/editor/gutter"), &gutter);
        if !emit_syntax_text(ui, props, position, window.base(), window.text()) {
            ui.text(NodeKey::from_str("kode/editor/line"), window.text());
        }
        ui.end();
    }
}

/// Chooses the fold chevron for a physical line's foldable range.
fn fold_glyph(state: &EditorState, line: u64) -> &'static str {
    state
        .projection
        .folding()
        .regions()
        .iter()
        .find(|region| region.start_line() == line)
        .map_or(" ", |region| if region.is_collapsed() { "▸" } else { "▾" })
}

/// Maps one sorted Git change record to its compact gutter marker.
fn git_glyph(props: &EditorProps, line: u64) -> &'static str {
    props
        .git_changes
        .binary_search_by_key(&line, |change| change.line())
        .ok()
        .and_then(|index| props.git_changes.get(index))
        .map_or(" ", |change| match change.kind() {
            super::GitChangeKind::Added => "+",
            super::GitChangeKind::Modified => "~",
            super::GitChangeKind::Deleted => "-",
        })
}

/// Emits syntax-colored spans when the cache fragment exactly matches the visible text window.
fn emit_syntax_text(
    ui: &mut SlotWriter,
    props: &EditorProps,
    position: VisualPosition,
    base: kode_buffer::ByteOffset,
    text: &str,
) -> bool {
    let Some(cache) = props.highlights.as_ref() else {
        return false;
    };
    let Some(segment) = cache
        .segments(position.physical_line)
        .and_then(|segments| segments.iter().find(|segment| segment.line_base == base))
        .filter(|segment| segment.revision == props.document.revision())
    else {
        return false;
    };
    if segment.spans.is_empty() {
        return false;
    }
    emit_spans(ui, position.physical_line, text, &segment.spans);
    true
}

/// Emits plain gaps and token spans with stable child keys under the current row scope.
fn emit_spans(ui: &mut SlotWriter, line: u64, text: &str, spans: &[HighlightSpan]) {
    let mut cursor = 0_usize;
    for (index, span) in spans.iter().enumerate() {
        let start = usize::try_from(span.start_byte)
            .unwrap_or(usize::MAX)
            .min(text.len());
        let end = usize::try_from(span.end_byte)
            .unwrap_or(usize::MAX)
            .min(text.len());
        if start < cursor
            || end <= start
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            continue;
        }
        if cursor < start
            && let Some(gap) = text.get(cursor..start)
        {
            ui.text(token_key(line, index as u64 * 2), gap);
        }
        if let Some(token) = text.get(start..end) {
            ui.text_styled(
                token_key(line, index as u64 * 2 + 1),
                StyleId(u32::from(span.token_kind)),
                token,
            );
            cursor = end;
        }
    }
    if cursor < text.len()
        && let Some(tail) = text.get(cursor..)
    {
        ui.text(token_key(line, spans.len() as u64 * 2), tail);
    }
}

/// Derives a stable semantic child key from physical line and token ordinal.
fn token_key(line: u64, token: u64) -> NodeKey {
    NodeKey::from_str("kode/editor/token")
        .child(line.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(token))
}
