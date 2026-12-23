// @author kongweiguang

//! Viewport-clipped caret and connected multi-cursor selection geometry.

use super::{EditorProps, EditorState};
use kode_buffer::CursorSelection;
use kpui::types::{Px, Rect};

/// Returns the caret rectangle in component-local logical pixels.
pub(super) fn caret_rect(state: &EditorState, props: &EditorProps) -> Rect<Px> {
    let Ok((line, column)) = props.document.line_column(state.caret) else {
        return Rect::from_xywh(
            props.gutter_width_px,
            0.0,
            1.0,
            props.line_height_px.max(1.0),
        );
    };
    let Some((row, column)) = state.projection.row_for_column(line, column) else {
        return Rect::from_xywh(
            props.gutter_width_px,
            0.0,
            1.0,
            props.line_height_px.max(1.0),
        );
    };
    let Some((top_row, top_offset)) = viewport_top(state) else {
        return Rect::from_xywh(
            props.gutter_width_px,
            0.0,
            1.0,
            props.line_height_px.max(1.0),
        );
    };
    let x = props.gutter_width_px + column as f32 * props.column_width_px;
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

/// Clips one directed selection to the visible visual-row interval and emits one rect per row.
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
    let Ok((start_line, start_column)) = props.document.line_column(start) else {
        return;
    };
    let Ok((end_line, end_column)) = props.document.line_column(end) else {
        return;
    };
    let Some((start_row, start_col)) = state.projection.row_for_column(start_line, start_column)
    else {
        return;
    };
    let Some((end_row, end_col)) = state.projection.row_for_column(end_line, end_column) else {
        return;
    };
    let first = start_row.max(top_row);
    let last = end_row.min(visible_end.saturating_sub(1));
    if first > last {
        return;
    }
    for row in first..=last {
        let x_start = if row == start_row { start_col } else { 0 };
        let columns = state.wrap_mode.columns().map_or_else(
            || (props.viewport_width_px / props.column_width_px.max(1.0)).ceil() as u64,
            u64::from,
        );
        let x_end = if row == end_row { end_col } else { columns };
        let width_columns = x_end.saturating_sub(x_start);
        let x = props.gutter_width_px + x_start as f32 * props.column_width_px;
        let y = (row.saturating_sub(top_row) as f32 * props.line_height_px) - top_offset;
        out.push(Rect::from_xywh(
            x,
            y,
            (width_columns as f32 * props.column_width_px).max(1.0),
            props.line_height_px.max(1.0),
        ));
    }
}

/// Resolves the first row and intra-row scroll offset from the framework's virtual index.
fn viewport_top(state: &EditorState) -> Option<(u64, f32)> {
    let (row, offset) = state.index.as_ref()?.row_at_offset(state.scroll_top)?;
    Some((row, offset.0 as f32))
}
