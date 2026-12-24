// @author kongweiguang

//! Bounded source measurement for exact sparse soft-wrap checkpoints.

use super::super::MeasuredWrap;
use super::{WrapBreak, WrapSource, WrapWindow};
use crate::view::geometry::LineGeometry;
use crate::view::{EditorDocument, ViewError};
use crate::{MAX_LINE_SLICE_BYTES, SyntaxError};

/// Reads and shapes one fragment, trimming any safe context before the requested boundary.
pub(super) fn read_wrap_window(
    source: WrapSource<'_>,
    offset: u64,
    limit: u64,
    display_column: u64,
    row_fill: u64,
) -> Result<WrapWindow, ViewError> {
    let max_bytes = limit.saturating_sub(offset).min(MAX_LINE_SLICE_BYTES);
    let window = source
        .document
        .read_line_window(source.line, offset, max_bytes)?;
    let base = window.base().0.saturating_sub(source.line_start.0);
    let skip = usize::try_from(offset.checked_sub(base).ok_or(ViewError::OffsetOverflow)?)
        .map_err(|_| ViewError::OffsetOverflow)?;
    let text = window
        .text()
        .get(skip..)
        .ok_or(ViewError::InvalidUtf8(window.base()))?;
    let geometry = LineGeometry::new(text, display_column);
    let (local_breaks, final_fill) = geometry.wrap_breaks_after(source.columns.max(1), row_fill);
    let breaks = local_breaks
        .into_iter()
        .map(|relative| WrapBreak {
            byte: offset.saturating_add(relative as u64),
            column: geometry.column_at_byte(relative, false),
        })
        .collect();
    let end_column = geometry.end_column();
    let end = base.saturating_add(window.text().len() as u64);
    Ok(WrapWindow {
        geometry,
        breaks,
        end,
        end_column,
        final_fill,
    })
}

/// Measures one logical line with bounded source windows and records sparse wrap boundaries.
pub(super) fn measure_line(
    document: &EditorDocument,
    physical_line: u64,
    columns: u64,
    column_width: f32,
) -> Result<MeasuredWrap, ViewError> {
    let (start, end) = document.line_range(physical_line)?;
    let line_len = end.0.saturating_sub(start.0);
    let mut offset = 0_u64;
    let mut display_column = 0_u64;
    let mut row_fill = 0_u64;
    let mut byte_breaks = Vec::new();
    let mut last_break_column = 0_u64;
    let mut wrap_count = 0_u64;
    while offset < line_len {
        let window = read_wrap_window(
            WrapSource {
                document,
                line: physical_line,
                line_start: start,
                columns,
            },
            offset,
            line_len,
            display_column,
            row_fill,
        )?;
        wrap_count = wrap_count.saturating_add(window.breaks.len() as u64);
        for boundary in window.breaks {
            if byte_breaks.len() < super::super::MAX_BREAKS_PER_LINE {
                byte_breaks.push(boundary.byte);
                last_break_column = boundary.column;
            }
        }
        display_column = window.end_column;
        row_fill = window.final_fill;
        if window.end <= offset {
            let absolute = start.checked_add(offset).ok_or(ViewError::OffsetOverflow)?;
            return Err(SyntaxError::EmptySourceRead(absolute).into());
        }
        offset = window.end;
    }
    let wraps = wrap_count.saturating_add(1).max(1);
    let _ = column_width;
    Ok(MeasuredWrap {
        physical_line,
        wraps,
        byte_breaks,
        last_break_column,
        expanded_start: 0,
        expanded_end: 0,
        prefix_extra: 0,
    })
}
