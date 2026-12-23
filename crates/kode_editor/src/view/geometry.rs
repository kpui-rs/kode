// @author kongweiguang

//! Shared shaped grapheme geometry for carets, selections, scrolling, and IME anchors.

mod cluster;
pub(super) use cluster::LineGeometry;

use super::{EditorProps, EditorState};
use crate::view::EditorDocument;
use kode_buffer::{ByteOffset, CursorSelection};
use kpui::types::{Px, Rect};

/// Returns the caret rectangle in component-local logical pixels.
pub(super) fn caret_rect(state: &EditorState, props: &EditorProps) -> Rect<Px> {
    let Ok((line, byte_column)) = props.document.line_column(state.caret) else {
        return fallback_caret(state, props);
    };
    let Some((row, column)) =
        state
            .projection
            .row_for_document_column(&props.document, line, byte_column, false)
    else {
        return fallback_caret(state, props);
    };
    let Some((top_row, top_offset)) = viewport_top(state) else {
        return fallback_caret(state, props);
    };
    let horizontal = if state.wrap_mode.columns().is_none() {
        state.horizontal_scroll_px.0 as f32
    } else {
        0.0
    };
    let x = props.gutter_width_px + column as f32 * props.column_width_px - horizontal;
    let y = (row.saturating_sub(top_row) as f32 * props.line_height_px) - top_offset;
    Rect::from_xywh(x, y, 1.0, props.line_height_px.max(1.0))
}

/// Produces per-visual-row rectangles so selections remain connected across wraps and folds.
pub(super) fn selection_rectangles(state: &EditorState, props: &EditorProps) -> Vec<Rect<Px>> {
    let Some((top_row, top_offset)) = viewport_top(state) else {
        return Vec::new();
    };
    let visible_rows = (props.viewport_height_px.max(0.0) / props.line_height_px.max(1.0)).ceil()
        as u64
        + u64::from(props.overscan_rows) * 2;
    let visible_end = top_row.saturating_add(visible_rows);
    let mut rects = Vec::new();
    for selection in &state.selections {
        append_selection_rects(
            &mut rects,
            *selection,
            state,
            props,
            top_row,
            top_offset,
            visible_end,
        );
    }
    rects
}

/// Clips one directed selection to visible rows and emits shaped in-row cell rectangles.
fn append_selection_rects(
    out: &mut Vec<Rect<Px>>,
    selection: CursorSelection,
    state: &EditorState,
    props: &EditorProps,
    top_row: u64,
    top_offset: f32,
    visible_end: u64,
) {
    let start = selection.min_byte();
    let end = selection.max_byte();
    let Ok((start_line, start_byte_column)) = props.document.line_column(start) else {
        return;
    };
    let Ok((end_line, end_byte_column)) = props.document.line_column(end) else {
        return;
    };
    let Some((start_row, start_col)) = state.projection.row_for_document_column(
        &props.document,
        start_line,
        start_byte_column,
        false,
    ) else {
        return;
    };
    let Some((end_row, end_col)) =
        state
            .projection
            .row_for_document_column(&props.document, end_line, end_byte_column, true)
    else {
        return;
    };
    let first = start_row.max(top_row);
    let last = end_row.min(visible_end.saturating_sub(1));
    if first > last {
        return;
    }
    let wrap_cells = state.wrap_mode.columns().map_or_else(
        || (props.viewport_width_px / props.column_width_px.max(1.0)).ceil() as u64,
        u64::from,
    );
    let horizontal = if state.wrap_mode.columns().is_none() {
        state.horizontal_scroll_px.0 as f32
    } else {
        0.0
    };
    for row in first..=last {
        let x_start = if row == start_row { start_col } else { 0 };
        let x_end = if row == end_row { end_col } else { wrap_cells };
        let width_cells = x_end.saturating_sub(x_start);
        let x = props.gutter_width_px + x_start as f32 * props.column_width_px - horizontal;
        let y = (row.saturating_sub(top_row) as f32 * props.line_height_px) - top_offset;
        out.push(Rect::from_xywh(
            x,
            y,
            (width_cells as f32 * props.column_width_px).max(1.0),
            props.line_height_px.max(1.0),
        ));
    }
}

/// Builds shaped geometry for a bounded line prefix that includes the target byte boundary.
pub(super) fn geometry_for_line_prefix(
    document: &EditorDocument,
    line: u64,
    byte_column: u64,
    _column_width: f32,
) -> Option<LineGeometry> {
    let max_bytes = byte_column
        .saturating_add(8)
        .clamp(1, crate::MAX_LINE_SLICE_BYTES);
    let window = document.read_line_window(line, 0, max_bytes).ok()?;
    Some(LineGeometry::new(window.text(), 0))
}

/// Snaps a document offset to a complete grapheme boundary while retaining UTF-8 validity.
pub(super) fn snap_grapheme_boundary(
    document: &EditorDocument,
    offset: ByteOffset,
    forward: bool,
) -> Option<ByteOffset> {
    if offset.0 > document.byte_len() {
        return None;
    }
    let (line, byte_column) = document.line_column(offset).ok()?;
    let window = document
        .read_line_window(
            line,
            byte_column.saturating_sub(8),
            byte_column
                .saturating_add(16)
                .min(crate::MAX_LINE_SLICE_BYTES),
        )
        .ok()?;
    let geometry = LineGeometry::new(window.text(), 0);
    let local = usize::try_from(offset.0.saturating_sub(window.base().0)).ok()?;
    window
        .base()
        .checked_add(geometry.snap_byte(local, forward) as u64)
}

/// Converts a component-local point to a safe document byte boundary through shaped line geometry.
pub(super) fn hit_test_offset(
    state: &EditorState,
    props: &EditorProps,
    x_px: f32,
    y_px: f32,
) -> Option<ByteOffset> {
    if !x_px.is_finite() || !y_px.is_finite() || props.column_width_px <= 0.0 {
        return None;
    }
    let (top_row, top_offset) = viewport_top(state)?;
    let row_delta = ((y_px + top_offset) / props.line_height_px.max(1.0))
        .floor()
        .max(0.0) as u64;
    let visual_row = top_row.saturating_add(row_delta);
    let position = state.projection.position(visual_row)?;
    let horizontal = if state.wrap_mode.columns().is_none() {
        state.horizontal_scroll_px.0 as f32
    } else {
        0.0
    };
    let in_row = ((x_px - props.gutter_width_px + horizontal) / props.column_width_px)
        .floor()
        .max(0.0) as u64;
    let target_column = state.wrap_mode.columns().map_or(in_row, |columns| {
        position
            .wrap_segment
            .saturating_mul(u64::from(columns))
            .saturating_add(in_row)
    });
    byte_at_display_column(&props.document, position.physical_line, target_column)
}

/// Maps a shaped horizontal display column back to a safe UTF-8 grapheme boundary.
pub(super) fn byte_at_display_column(
    document: &EditorDocument,
    line: u64,
    display_column: u64,
) -> Option<ByteOffset> {
    let window = document
        .read_line_window(line, 0, crate::MAX_LINE_SLICE_BYTES)
        .ok()?;
    let geometry = LineGeometry::new(window.text(), 0);
    let byte = geometry.byte_at_column(display_column, false);
    window.base().checked_add(byte as u64)
}

/// Resolves the first row and intra-row scroll offset from the framework's virtual index.
fn viewport_top(state: &EditorState) -> Option<(u64, f32)> {
    let (row, offset) = state.index.as_ref()?.row_at_offset(state.scroll_top)?;
    Some((row, offset.0 as f32))
}

fn fallback_caret(state: &EditorState, props: &EditorProps) -> Rect<Px> {
    let horizontal = if state.wrap_mode.columns().is_none() {
        state.horizontal_scroll_px.0 as f32
    } else {
        0.0
    };
    Rect::from_xywh(
        props.gutter_width_px - horizontal,
        0.0,
        1.0,
        props.line_height_px.max(1.0),
    )
}
