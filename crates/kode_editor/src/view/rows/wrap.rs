// @author kongweiguang

//! Exact soft-wrap walking from sparse checkpoints with bounded source windows.

mod measure;

use super::super::geometry::{self, LineGeometry};
use super::{MeasuredWrap, VisualProjection};
use crate::view::{EditorDocument, ViewError};
use kode_buffer::ByteOffset;

/// Editor line wrapping policy.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WrapMode {
    /// Preserve physical lines even when they exceed the viewport width.
    #[default]
    HardNoWrap,
    /// Wrap by the viewport width and the configured average glyph advance.
    SoftWrap {
        /// Logical viewport width.
        viewport_width_px: f32,
        /// Average logical width of one text column.
        column_width_px: f32,
    },
    /// Word- and CJK-kinsoku-aware soft wrapping with continuation indent cap (`<= width / 2`).
    Word {
        /// Logical viewport width.
        viewport_width_px: f32,
        /// Average logical width of one text column.
        column_width_px: f32,
        /// Tab stop width in display cells.
        tab_width: usize,
    },
}

impl WrapMode {
    /// Returns validated wrap cells and the configured average advance for shaped line geometry.
    pub(super) fn columns_and_width(self) -> Option<(u32, f32)> {
        match self {
            Self::HardNoWrap => None,
            Self::SoftWrap {
                column_width_px, ..
            }
            | Self::Word {
                column_width_px, ..
            } => Some((self.columns().unwrap_or(1), column_width_px.max(1.0))),
        }
    }

    /// Returns the effective byte-column width for soft wrap, or `None` for hard nowrap.
    #[must_use]
    pub fn columns(self) -> Option<u32> {
        match self {
            Self::HardNoWrap => None,
            Self::SoftWrap {
                viewport_width_px,
                column_width_px,
            }
            | Self::Word {
                viewport_width_px,
                column_width_px,
                ..
            } if viewport_width_px.is_finite()
                && column_width_px.is_finite()
                && column_width_px > 0.0 =>
            {
                Some(
                    (viewport_width_px / column_width_px)
                        .floor()
                        .clamp(1.0, u32::MAX as f32) as u32,
                )
            }
            Self::SoftWrap { .. } | Self::Word { .. } => Some(1),
        }
    }

    /// Returns the configured tab width when using [`Self::Word`], defaulting to 4.
    #[must_use]
    pub const fn tab_width(self) -> usize {
        match self {
            Self::Word { tab_width, .. } if tab_width > 0 => tab_width,
            _ => 4,
        }
    }
}

/// One measured wrap boundary in line-relative byte and absolute display columns.
#[derive(Clone, Copy, Debug)]
struct WrapBreak {
    byte: u64,
    column: u64,
}

/// Resolved visual-row start in line-relative byte and absolute display columns.
#[derive(Clone, Copy, Debug)]
struct WrapStart {
    byte: u64,
    column: u64,
}

/// Immutable source identity and wrap policy shared by bounded reads.
#[derive(Clone, Copy)]
struct WrapSource<'a> {
    document: &'a EditorDocument,
    line: u64,
    line_start: ByteOffset,
    columns: u64,
}

/// One bounded shaped fragment with absolute line-relative wrap breaks.
struct WrapWindow {
    geometry: LineGeometry,
    breaks: Vec<WrapBreak>,
    end: u64,
    end_column: u64,
    final_fill: u64,
}

/// Streaming wrap state anchored at a genuine visual-row start.
struct WrapCursor<'a> {
    document: &'a EditorDocument,
    line: u64,
    line_start: ByteOffset,
    line_len: u64,
    columns: u64,
    segment: u64,
    segment_column: u64,
    offset: u64,
    display_column: u64,
    row_fill: u64,
}

impl<'a> WrapCursor<'a> {
    /// Starts from an exact checkpoint without rescanning the line prefix.
    fn new(
        document: &'a EditorDocument,
        line: u64,
        segment: u64,
        offset: u64,
        display_column: u64,
        columns: u64,
    ) -> Option<Self> {
        let (line_start, line_end) = document.line_range(line).ok()?;
        let line_len = line_end.0.saturating_sub(line_start.0);
        if offset > line_len {
            return None;
        }
        Some(Self {
            document,
            line,
            line_start,
            line_len,
            columns,
            segment,
            segment_column: display_column,
            offset,
            display_column,
            row_fill: 0,
        })
    }

    /// Reads the next bounded fragment without losing partial-row fill state.
    fn read_window_until(&self, limit: u64) -> Option<WrapWindow> {
        measure::read_wrap_window(
            WrapSource {
                document: self.document,
                line: self.line,
                line_start: self.line_start,
                columns: self.columns,
            },
            self.offset,
            limit,
            self.display_column,
            self.row_fill,
        )
        .ok()
    }

    /// Advances only after a fragment makes strict byte progress.
    fn advance(&mut self, window: WrapWindow) -> Option<()> {
        if window.end <= self.offset {
            return None;
        }
        self.offset = window.end;
        self.display_column = window.end_column;
        self.row_fill = window.final_fill;
        Some(())
    }

    /// Converts a byte in the current fragment to its exact visual row and cell.
    fn position_in_window(
        &self,
        window: &WrapWindow,
        target: u64,
        forward: bool,
        first_row: u64,
    ) -> Option<(u64, u64)> {
        let local = usize::try_from(target.checked_sub(self.offset)?)
            .ok()?
            .min(window.geometry.text_len());
        let absolute = window.geometry.column_at_byte(local, forward);
        let in_row = absolute.saturating_sub(self.segment_column);
        Some((
            first_row.saturating_add(self.segment),
            in_row.min(self.columns.max(1).saturating_sub(1)),
        ))
    }
}

/// Finds the sparse record for one physical line without linear scanning.
fn record_for_line(projection: &VisualProjection, physical_line: u64) -> Option<&MeasuredWrap> {
    projection
        .measured
        .binary_search_by_key(&physical_line, |record| record.physical_line)
        .ok()
        .and_then(|index| projection.measured.get(index))
}

/// Resolves any segment start, recomputing past the retained vector instead of returning zero.
pub(super) fn start_byte(
    projection: &VisualProjection,
    document: &EditorDocument,
    physical_line: u64,
    wrap_segment: u64,
    columns: u64,
) -> Option<u64> {
    let Some(record) = record_for_line(projection, physical_line) else {
        return (wrap_segment == 0).then_some(0);
    };
    if wrap_segment >= record.wraps {
        return None;
    }
    if wrap_segment == 0 {
        return Some(0);
    }
    let cached_index = usize::try_from(wrap_segment.saturating_sub(1)).ok()?;
    if let Some(byte) = record.byte_breaks.get(cached_index) {
        return Some(*byte);
    }
    stream_start(document, physical_line, record, wrap_segment, columns).map(|start| start.byte)
}

/// Recomputes from the last retained checkpoint and returns exact byte and column state.
fn stream_start(
    document: &EditorDocument,
    physical_line: u64,
    record: &MeasuredWrap,
    wrap_segment: u64,
    columns: u64,
) -> Option<WrapStart> {
    let cached = record.byte_breaks.len() as u64;
    let offset = record.byte_breaks.last().copied().unwrap_or(0);
    let column = if cached == 0 {
        0
    } else {
        record.last_break_column
    };
    let mut cursor = WrapCursor::new(document, physical_line, cached, offset, column, columns)?;
    while cursor.offset < cursor.line_len {
        let window = cursor.read_window_until(cursor.line_len)?;
        for boundary in &window.breaks {
            cursor.segment = cursor.segment.saturating_add(1);
            if cursor.segment == wrap_segment {
                return Some(WrapStart {
                    byte: boundary.byte,
                    column: boundary.column,
                });
            }
        }
        cursor.advance(window)?;
    }
    None
}

/// Resolves a row start with its absolute column for row-local hit testing.
fn start_geometry(
    projection: &VisualProjection,
    document: &EditorDocument,
    physical_line: u64,
    wrap_segment: u64,
    columns: u64,
) -> Option<WrapStart> {
    let Some(record) = record_for_line(projection, physical_line) else {
        return (wrap_segment == 0).then_some(WrapStart { byte: 0, column: 0 });
    };
    if wrap_segment >= record.wraps {
        return None;
    }
    if wrap_segment == 0 {
        return Some(WrapStart { byte: 0, column: 0 });
    }
    let cached_index = usize::try_from(wrap_segment.saturating_sub(1)).ok()?;
    if let Some(byte) = record.byte_breaks.get(cached_index) {
        let column = if cached_index + 1 == record.byte_breaks.len() {
            record.last_break_column
        } else {
            geometry::display_column_at_byte(document, physical_line, *byte)?
        };
        return Some(WrapStart {
            byte: *byte,
            column,
        });
    }
    stream_start(document, physical_line, record, wrap_segment, columns)
}

/// Resolves the exclusive end of a visual row from the next exact wrap start.
fn end_byte(
    projection: &VisualProjection,
    document: &EditorDocument,
    physical_line: u64,
    wrap_segment: u64,
    columns: u64,
) -> Option<u64> {
    let (line_start, line_end) = document.line_range(physical_line).ok()?;
    let line_len = line_end.0.saturating_sub(line_start.0);
    let Some(record) = record_for_line(projection, physical_line) else {
        return (wrap_segment == 0).then_some(line_len);
    };
    if wrap_segment >= record.wraps {
        return None;
    }
    let next = wrap_segment.checked_add(1)?;
    if next < record.wraps {
        start_byte(projection, document, physical_line, next, columns)
    } else {
        Some(line_len)
    }
}

/// Hit-tests inside the actual measured row and clamps overflow to that row's end.
pub(super) fn hit_test(
    projection: &VisualProjection,
    document: &EditorDocument,
    physical_line: u64,
    wrap_segment: u64,
    in_row: u64,
    columns: u64,
) -> Option<ByteOffset> {
    let start = start_geometry(projection, document, physical_line, wrap_segment, columns)?;
    let end = end_byte(projection, document, physical_line, wrap_segment, columns)?;
    let mut cursor = WrapCursor::new(
        document,
        physical_line,
        wrap_segment,
        start.byte,
        start.column,
        columns,
    )?;
    if start.byte == end {
        return cursor.line_start.checked_add(start.byte);
    }
    let target_column = start.column.saturating_add(in_row);
    while cursor.offset < end {
        let window = cursor.read_window_until(end)?;
        let local = window.geometry.byte_at_column(target_column, false);
        if target_column > window.end_column && window.end < end {
            cursor.advance(window)?;
            continue;
        }
        return cursor
            .line_start
            .checked_add(cursor.offset)?
            .checked_add(local as u64);
    }
    None
}

/// Maps a document byte through cached and streamed breaks without segment collapse.
pub(super) fn locate_byte(
    projection: &VisualProjection,
    document: &EditorDocument,
    physical_line: u64,
    byte_column: u64,
    forward: bool,
    first_row: u64,
    columns: u64,
) -> Option<(u64, u64)> {
    let Some(record) = record_for_line(projection, physical_line) else {
        let column = geometry::display_column_at_byte(document, physical_line, byte_column)?;
        return Some((first_row, column.min(columns.max(1).saturating_sub(1))));
    };
    let (line_start, line_end) = document.line_range(physical_line).ok()?;
    let line_len = line_end.0.saturating_sub(line_start.0);
    if line_len == 0 {
        return Some((first_row, 0));
    }
    let target = byte_column.min(line_len);
    let cached = record
        .byte_breaks
        .partition_point(|boundary| *boundary <= target);
    let segment_start = if cached == 0 {
        0
    } else {
        record.byte_breaks.get(cached - 1).copied()?
    };
    let segment_column = if cached == 0 {
        0
    } else if cached == record.byte_breaks.len() {
        record.last_break_column
    } else {
        geometry::display_column_at_byte(document, physical_line, segment_start)?
    };
    let mut cursor = WrapCursor::new(
        document,
        physical_line,
        cached as u64,
        segment_start,
        segment_column,
        columns,
    )?;
    locate_from_cursor(&mut cursor, target, forward, first_row)
}

/// Walks from the latest cached break until the target's actual segment is known.
fn locate_from_cursor(
    cursor: &mut WrapCursor<'_>,
    target: u64,
    forward: bool,
    first_row: u64,
) -> Option<(u64, u64)> {
    while cursor.offset < cursor.line_len {
        let window = cursor.read_window_until(cursor.line_len)?;
        for boundary in &window.breaks {
            if target < boundary.byte {
                return cursor.position_in_window(&window, target, forward, first_row);
            }
            cursor.segment = cursor.segment.saturating_add(1);
            cursor.segment_column = boundary.column;
        }
        if target < window.end || window.end == cursor.line_len {
            return cursor.position_in_window(&window, target, forward, first_row);
        }
        cursor.advance(window)?;
    }
    None
}

/// Measures one line through the bounded measurement submodule.
pub(super) fn measure_line(
    document: &EditorDocument,
    physical_line: u64,
    columns: u64,
    column_width: f32,
) -> Result<MeasuredWrap, ViewError> {
    measure::measure_line(document, physical_line, columns, column_width)
}

/// Measures one line using word- and CJK-kinsoku-aware soft wrap breaks.
pub(super) fn measure_word_line(
    document: &EditorDocument,
    physical_line: u64,
    columns: u64,
    tab_width: usize,
) -> Result<MeasuredWrap, ViewError> {
    let window = document.read_line_window(physical_line, 0, crate::MAX_LINE_SLICE_BYTES)?;
    let text = window.text().trim_end_matches(['\r', '\n']);
    let breaks = super::word_wrap::compute_word_wrap_breaks(text, columns as usize, tab_width);
    let wraps = breaks.rows() as u64;
    let last_break_column = breaks.seg_starts.last().map_or(0, |&b| {
        geometry::display_column_at_byte(document, physical_line, b as u64).unwrap_or(0)
    });
    let byte_breaks = breaks.seg_starts.into_iter().map(|b| b as u64).collect();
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
