// @author kongweiguang

//! Shared shaped grapheme geometry for carets, selections, scrolling, and IME anchors.

mod cluster;
pub(super) use cluster::LineGeometry;

use super::{EditorProps, EditorState};
use crate::view::EditorDocument;
use kode_buffer::{ByteOffset, CursorSelection};
use kpui::types::{Px, Rect};

/// Initial context before a target; document windows extend it to whole edge clusters.
const INITIAL_GRAPHEME_CONTEXT_BYTES: u64 = 16;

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

/// Builds shaped geometry for a bounded window around the target byte column.
///
/// Reads a slice centered on `byte_column` (not from line start) so a `>= 1 MiB`
/// single line only materializes the visible neighborhood with exact UTF-8 and
/// grapheme boundaries. Initial context is extended dynamically at incomplete edges.
/// Returns the geometry plus the window's absolute base offset and relative base.
pub(super) fn geometry_around_byte(
    document: &EditorDocument,
    line: u64,
    byte_column: u64,
) -> Option<(LineGeometry, ByteOffset, u64)> {
    let (line_start, line_end) = document.line_range(line).ok()?;
    let line_len = line_end.0.saturating_sub(line_start.0);
    let target = byte_column.min(line_len);
    let window_offset = target.saturating_sub(INITIAL_GRAPHEME_CONTEXT_BYTES);
    let max_bytes = INITIAL_GRAPHEME_CONTEXT_BYTES
        .saturating_mul(2)
        .saturating_add(8)
        .min(crate::MAX_LINE_SLICE_BYTES);
    let window = document
        .read_line_window(line, window_offset, max_bytes)
        .ok()?;
    let base_relative = window.base().0.saturating_sub(line_start.0);
    let geometry = LineGeometry::new(window.text(), 0);
    Some((geometry, window.base(), base_relative))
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
    let (geometry, window_base, base_relative) = geometry_around_byte(document, line, byte_column)?;
    let local = usize::try_from(byte_column.saturating_sub(base_relative)).ok()?;
    window_base.checked_add(geometry.snap_byte(local, forward) as u64)
}

/// Converts a point through the actual measured row range, never an assumed byte column.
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
    if let Some(columns) = state.wrap_mode.columns() {
        state.projection.wrap_hit_test(
            &props.document,
            position.physical_line,
            position.wrap_segment,
            in_row,
            u64::from(columns),
        )
    } else {
        byte_at_display_column(&props.document, position.physical_line, in_row)
    }
}

/// Maps a shaped horizontal display column back to a safe UTF-8 grapheme boundary.
///
/// For huge single lines, walks bounded windows from the line start until the target
/// display column is reached, so memory stays bounded by one slice at a time.
pub(super) fn byte_at_display_column(
    document: &EditorDocument,
    line: u64,
    display_column: u64,
) -> Option<ByteOffset> {
    let (line_start, line_end) = document.line_range(line).ok()?;
    let line_len = line_end.0.saturating_sub(line_start.0);
    if line_len == 0 {
        return Some(line_start);
    }
    let mut offset = 0_u64;
    let mut column = 0_u64;
    while offset < line_len {
        let window = document
            .read_line_window(line, offset, crate::MAX_LINE_SLICE_BYTES)
            .ok()?;
        if window.text().is_empty() {
            break;
        }
        let geometry = LineGeometry::new(window.text(), column);
        if display_column <= geometry.end_column() {
            let local_byte = geometry.byte_at_column(display_column, false);
            return window.base().checked_add(local_byte as u64);
        }
        column = geometry.end_column();
        offset = window.base().0.saturating_sub(line_start.0) + window.text().len() as u64;
    }
    Some(line_end)
}

/// Computes the display column of a byte offset within one line by walking bounded
/// windows from the line start. Used for hard-no-wrap caret and hit-test geometry.
pub(super) fn display_column_at_byte(
    document: &EditorDocument,
    line: u64,
    byte_column: u64,
) -> Option<u64> {
    let (line_start, line_end) = document.line_range(line).ok()?;
    let line_len = line_end.0.saturating_sub(line_start.0);
    let target = byte_column.min(line_len);
    if target == 0 {
        return Some(0);
    }
    let mut offset = 0_u64;
    let mut column = 0_u64;
    while offset < target {
        let window = document
            .read_line_window(line, offset, crate::MAX_LINE_SLICE_BYTES)
            .ok()?;
        if window.text().is_empty() {
            break;
        }
        let base_relative = window.base().0.saturating_sub(line_start.0);
        let geometry = LineGeometry::new(window.text(), column);
        let local_target = usize::try_from(target.saturating_sub(base_relative))
            .ok()?
            .min(geometry.text_len());
        if base_relative.saturating_add(geometry.text_len() as u64) >= target {
            return Some(geometry.column_at_byte(local_target, false));
        }
        column = geometry.end_column();
        offset = base_relative.saturating_add(window.text().len() as u64);
    }
    Some(column)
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

#[cfg(test)]
mod tests {
    use super::{byte_at_display_column, display_column_at_byte, snap_grapheme_boundary};
    use crate::EditorDocument;
    use kode_buffer::ByteOffset;

    /// Verifies a `>= 1 MiB` single line shapes only bounded windows with exact
    /// grapheme boundaries at slice edges, never reading the whole line.
    #[test]
    fn huge_single_line_geometry_uses_bounded_windows() {
        let chunk = "x".repeat(64 * 1024);
        let mut text = String::with_capacity(1024 * 1024 + 64);
        for _ in 0..16 {
            text.push_str(&chunk);
        }
        text.push('中');
        text.push_str("tail");
        let document = EditorDocument::from_text("huge.rs", &text).unwrap();
        assert!(document.byte_len() > 1024 * 1024);

        // Snap a grapheme boundary in the middle of the huge line.
        let mid = ByteOffset(512 * 1024);
        let snapped = snap_grapheme_boundary(&document, mid, false).unwrap();
        assert!(snapped.0 <= mid.0);
        assert!(mid.0 - snapped.0 < 64 * 1024);

        // Display-column lookup walks bounded windows from the line start.
        let byte_at = byte_at_display_column(&document, 0, 1000).unwrap();
        assert!(byte_at.0 <= 1000 + 8);

        // Display column at a byte deep in the line accumulates across windows.
        let column = display_column_at_byte(&document, 0, 512 * 1024).unwrap();
        assert!(column >= 512 * 1024 - 8);

        // The CJK character near the end maps to a double-width cell.
        let cjk_byte = document.byte_len() - 7; // CJK char is 3 bytes + "tail" is 4 bytes.
        let cjk_column = display_column_at_byte(&document, 0, cjk_byte).unwrap();
        let after_cjk = display_column_at_byte(&document, 0, cjk_byte + 3).unwrap();
        assert_eq!(after_cjk - cjk_column, 2);
    }

    /// Verifies caret stepping across CRLF, CJK, combining marks, and Emoji ZWJ.
    #[test]
    fn grapheme_stepping_covers_crlf_cjk_combining_and_zwj() {
        let document =
            EditorDocument::from_text("test.rs", "a\r\nb中e\u{301}👩\u{200d}💻z").unwrap();

        // CRLF is a single line break; line 0 content is "a".
        let (line0, _) = document.line_range(0).unwrap();
        let (line1, _) = document.line_range(1).unwrap();
        assert_eq!(line1.0 - line0.0, 3); // 'a' + '\r\n'

        // Snap forward from inside the CJK character lands on its far boundary.
        let cjk_start = line1.0 + 1; // after 'b'
        let snapped_back = snap_grapheme_boundary(&document, ByteOffset(cjk_start + 1), false);
        let snapped_fwd = snap_grapheme_boundary(&document, ByteOffset(cjk_start + 1), true);
        assert_eq!(snapped_back, Some(ByteOffset(cjk_start)));
        assert_eq!(snapped_fwd, Some(ByteOffset(cjk_start + 3)));

        // Combining mark sequence snaps as one cluster.
        let combining_start = cjk_start + 3; // after the CJK character
        let snap_combining =
            snap_grapheme_boundary(&document, ByteOffset(combining_start + 2), false);
        assert_eq!(snap_combining, Some(ByteOffset(combining_start)));

        // Emoji ZWJ sequence snaps as one cluster spanning 11 bytes.
        let emoji_start = combining_start + 3; // after 'e\u{301}'
        let snap_emoji = snap_grapheme_boundary(&document, ByteOffset(emoji_start + 5), true);
        assert_eq!(snap_emoji, Some(ByteOffset(emoji_start + 11)));
    }

    /// Keeps a ZWJ emoji intact when the requested 64 KiB seam follows its first scalar.
    #[test]
    fn window_extends_past_zwj_cluster_at_64_kib_seam() {
        let mut text = "x".repeat(65_532);
        text.push_str("👩\u{200d}💻");
        let document = EditorDocument::from_text("emoji.rs", &text).unwrap();

        let window = document.read_line_window(0, 65_532, 4).unwrap();
        assert_eq!(window.base(), ByteOffset(65_532));
        assert_eq!(window.text(), "👩\u{200d}💻");
    }

    /// Extends geometry context across combining runs larger than the old 16-byte snap.
    #[test]
    fn window_and_snap_keep_long_combining_run_intact() {
        let cluster = format!("a{}", "\u{301}".repeat(24));
        let text = format!("{cluster}b");
        let document = EditorDocument::from_text("combining.rs", &text).unwrap();

        let window = document.read_line_window(0, 0, 20).unwrap();
        assert_eq!(window.text(), cluster);
        assert_eq!(
            snap_grapheme_boundary(&document, ByteOffset(10), false),
            Some(ByteOffset(0))
        );
        assert_eq!(
            snap_grapheme_boundary(&document, ByteOffset(10), true),
            Some(ByteOffset(cluster.len() as u64))
        );
    }

    /// Every returned edge matches full-line UAX #29 segmentation and covers the request.
    #[test]
    fn windows_match_full_line_grapheme_boundaries() {
        use kpui::types::text_span::compute_grapheme_boundaries;

        let text = format!("ab\u{600}x🇺🇸🇨🇦🇯🇵👩\u{200d}💻e{}中", "\u{301}".repeat(24));
        let document = EditorDocument::from_text("unicode.rs", &text).unwrap();
        let boundaries = compute_grapheme_boundaries(&text);
        let floor = |mut offset| {
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        for offset in 0..=text.len() {
            for max_bytes in [0, 1, 4, 16, 64] {
                let window = document
                    .read_line_window(0, offset as u64, max_bytes)
                    .unwrap();
                let start = window.base().0 as usize;
                let end = start + window.text().len();
                let requested_start = floor(offset);
                let requested_end = floor((requested_start + max_bytes as usize).min(text.len()));
                if max_bytes == 0 {
                    assert_eq!(start, end, "zero-byte read at {offset}");
                }
                assert!(boundaries.contains(&start), "start {start} at {offset}");
                assert!(boundaries.contains(&end), "end {end} at {offset}");
                assert!(
                    start <= requested_start,
                    "start {start} exceeds {requested_start} at {offset}"
                );
                if max_bytes > 0 {
                    assert!(
                        end >= requested_end,
                        "end {end} precedes {requested_end} at {offset}, max {max_bytes}"
                    );
                }
            }
        }
    }
}
