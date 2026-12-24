// @author kongweiguang

//! Grapheme-safe bounded windows with exact UAX #29 edge continuation.

use super::{EditorTextSource, ViewError};
use crate::MAX_LINE_SLICE_BYTES;
use kode_buffer::ByteOffset;
use kpui::types::text_span::compute_grapheme_boundaries;

const ANCHOR_SCAN_BYTES: u64 = MAX_LINE_SLICE_BYTES;
const MAX_GRAPHEME_CLUSTER_BYTES: usize = 1024 * 1024;
const MAX_GRAPHEME_WINDOW_BYTES: u64 = MAX_LINE_SLICE_BYTES + 2 * MAX_GRAPHEME_CLUSTER_BYTES as u64;

/// Finds safe outer boundaries without ever exposing a partial edge cluster.
pub(super) fn read_window(
    source: &dyn EditorTextSource,
    line_start: ByteOffset,
    line_end: ByteOffset,
    byte_offset: u64,
    max_bytes: u64,
) -> Result<(ByteOffset, ByteOffset), ViewError> {
    let requested_start = line_start
        .checked_add(byte_offset)
        .ok_or(ViewError::OffsetOverflow)?
        .min(line_end);
    let requested_start = utf8_floor(source, requested_start, line_start)?;
    let requested_end = ByteOffset(
        requested_start
            .0
            .saturating_add(max_bytes.min(MAX_LINE_SLICE_BYTES))
            .min(line_end.0),
    );
    let requested_end = utf8_floor(source, requested_end, requested_start)?;
    let anchor = find_anchor(source, line_start, requested_start)?;
    WindowScan::new(
        source,
        line_end,
        requested_start,
        requested_end,
        anchor,
        max_bytes == 0,
    )
    .run()
}

/// Floors an offset to UTF-8, rejecting an invalid source instead of looping blindly.
fn utf8_floor(
    source: &dyn EditorTextSource,
    mut offset: ByteOffset,
    lower_bound: ByteOffset,
) -> Result<ByteOffset, ViewError> {
    for _ in 0..4 {
        if offset == lower_bound || source.is_boundary(offset)? {
            return Ok(offset);
        }
        offset = ByteOffset(offset.0.checked_sub(1).ok_or(ViewError::OffsetOverflow)?);
    }
    if source.is_boundary(offset)? {
        Ok(offset)
    } else {
        Err(ViewError::InvalidUtf8(offset))
    }
}

/// Finds a nearby context-independent GB999 anchor, or falls back to the line start.
fn find_anchor(
    source: &dyn EditorTextSource,
    line_start: ByteOffset,
    requested_start: ByteOffset,
) -> Result<ByteOffset, ViewError> {
    if requested_start == line_start {
        return Ok(line_start);
    }
    let scan_start = ByteOffset(
        requested_start
            .0
            .saturating_sub(ANCHOR_SCAN_BYTES)
            .max(line_start.0),
    );
    let scan_start = utf8_floor(source, scan_start, line_start)?;
    let bytes = source.read_range(scan_start, requested_start)?;
    for index in (1..bytes.len()).rev() {
        if is_printable_ascii(bytes[index - 1]) && is_printable_ascii(bytes[index]) {
            return scan_start
                .checked_add(index as u64)
                .ok_or(ViewError::OffsetOverflow);
        }
    }
    Ok(line_start)
}

/// Printable ASCII pairs cannot participate in a cross-boundary Unicode rule.
const fn is_printable_ascii(byte: u8) -> bool {
    byte >= 0x20 && byte <= 0x7e
}

/// Streaming segmentation state retaining only the unconfirmed trailing cluster.
struct WindowScan<'a> {
    source: &'a dyn EditorTextSource,
    line_end: ByteOffset,
    requested_start: ByteOffset,
    requested_end: ByteOffset,
    carry_start: ByteOffset,
    cursor: ByteOffset,
    carry: String,
    safe_start: ByteOffset,
    empty: bool,
}

impl<'a> WindowScan<'a> {
    /// Starts at an anchor already known to be a genuine grapheme boundary.
    fn new(
        source: &'a dyn EditorTextSource,
        line_end: ByteOffset,
        requested_start: ByteOffset,
        requested_end: ByteOffset,
        anchor: ByteOffset,
        empty: bool,
    ) -> Self {
        Self {
            source,
            line_end,
            requested_start,
            requested_end,
            carry_start: anchor,
            cursor: anchor,
            carry: String::new(),
            safe_start: anchor,
            empty,
        }
    }

    /// Advances until both requested edges lie on confirmed cluster boundaries.
    fn run(mut self) -> Result<(ByteOffset, ByteOffset), ViewError> {
        loop {
            if let Some(range) = self.accept_position(self.carry_start)? {
                return Ok(range);
            }
            if self.cursor == self.line_end {
                return self.finish(self.line_end);
            }
            self.append_chunk()?;
            let boundaries = compute_grapheme_boundaries(&self.carry);
            if let Some(range) = self.accept_internal(&boundaries)? {
                return Ok(range);
            }
            if self.cursor == self.line_end {
                return self.finish(self.line_end);
            }
            self.retain_trailing_cluster(&boundaries)?;
        }
    }

    /// Records a known boundary and finishes when it reaches the requested end.
    fn accept_position(
        &mut self,
        position: ByteOffset,
    ) -> Result<Option<(ByteOffset, ByteOffset)>, ViewError> {
        if position <= self.requested_start {
            self.safe_start = position;
        }
        if position >= self.requested_end {
            return self.finish(position).map(Some);
        }
        Ok(None)
    }

    /// Finishes at the requested end, or at the safe start for a zero-byte read.
    fn finish(&self, position: ByteOffset) -> Result<(ByteOffset, ByteOffset), ViewError> {
        let end = if self.empty {
            self.safe_start
        } else {
            position
        };
        checked_range(self.safe_start, end)
    }

    /// Accepts only internal boundaries; the final slice endpoint remains unconfirmed.
    fn accept_internal(
        &mut self,
        boundaries: &[usize],
    ) -> Result<Option<(ByteOffset, ByteOffset)>, ViewError> {
        let internal_end = boundaries.len().saturating_sub(1);
        for &relative in boundaries.iter().take(internal_end).skip(1) {
            let position = self
                .carry_start
                .checked_add(relative as u64)
                .ok_or(ViewError::OffsetOverflow)?;
            if let Some(range) = self.accept_position(position)? {
                return Ok(Some(range));
            }
        }
        Ok(None)
    }

    /// Appends one bounded UTF-8 chunk while retaining the prior trailing cluster.
    fn append_chunk(&mut self) -> Result<(), ViewError> {
        let proposed = ByteOffset(
            self.cursor
                .0
                .saturating_add(MAX_LINE_SLICE_BYTES)
                .min(self.line_end.0),
        );
        let chunk_end = utf8_floor(self.source, proposed, self.cursor)?;
        if chunk_end == self.cursor {
            return Err(ViewError::InvalidUtf8(self.cursor));
        }
        let bytes = self.source.read_range(self.cursor, chunk_end)?;
        let text = String::from_utf8(bytes).map_err(|_| ViewError::InvalidUtf8(self.cursor))?;
        self.carry.push_str(&text);
        self.cursor = chunk_end;
        Ok(())
    }

    /// Drops confirmed prefixes and guards memory before an unbounded cluster grows.
    fn retain_trailing_cluster(&mut self, boundaries: &[usize]) -> Result<(), ViewError> {
        let split = boundaries
            .get(boundaries.len().saturating_sub(2))
            .copied()
            .unwrap_or(0);
        if split > 0 {
            self.carry_start = self
                .carry_start
                .checked_add(split as u64)
                .ok_or(ViewError::OffsetOverflow)?;
            drop(self.carry.drain(..split));
        }
        if self.carry.len() > MAX_GRAPHEME_CLUSTER_BYTES {
            return Err(ViewError::GraphemeClusterTooLong(self.carry_start));
        }
        Ok(())
    }
}

/// Rejects pathological extension before the final source copy can allocate excessively.
fn checked_range(
    start: ByteOffset,
    end: ByteOffset,
) -> Result<(ByteOffset, ByteOffset), ViewError> {
    if end.0.saturating_sub(start.0) > MAX_GRAPHEME_WINDOW_BYTES {
        return Err(ViewError::GraphemeClusterTooLong(start));
    }
    Ok((start, end))
}
