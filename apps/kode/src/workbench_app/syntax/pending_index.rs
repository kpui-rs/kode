// @author kongweiguang
#![deny(unsafe_code)]

//! Progressive head-window line projection while a large file's sparse index is still building.
//!
//! Design constraint: never surface `BufferError::IndexPending` as a red viewport error. While
//! background sparse indexing advances through coarse 256 KiB blocks, read at most one bounded
//! head chunk on demand so lines `1..=N` render immediately and smoothly transition to exact
//! indexed seeking once published blocks cover the requested viewport.

use kode_buffer::{BufferError, ByteOffset, MAX_BOUNDED_WINDOW_BYTES, TextBuffer};

use super::{LineSlice, LineWindow, MAX_LINE_SLICE_BYTES, read_line_slice};

/// Reads the visible line window without failing on `BufferError::IndexPending`.
///
/// Prefers exact `read_line_slice` whenever published coarse blocks already cover a line, and
/// falls back to a single bounded head scan (`<= 256 KiB`) while early blocks are pending.
pub(super) fn read_pending_slices(
    buffer: &TextBuffer,
    window: LineWindow,
) -> Result<Vec<(u64, LineSlice)>, String> {
    let mut head_lines: Option<Vec<(u64, u64, String)>> = None;
    let mut out = Vec::new();
    let known_total = buffer.line_count();
    let requested_end = window.start_line.saturating_add(window.max_lines);
    let scan_end = requested_end.max(known_total.min(requested_end));
    for index in window.start_line..scan_end {
        match read_line_slice(
            buffer,
            index,
            window.start_col,
            window.max_cols,
            window.cursor_offset,
        ) {
            Ok(slice) => out.push((index, slice)),
            Err(_) => {
                // Retry only through the bounded head fallback for pending sparse indices.
                let is_pending = matches!(
                    buffer.line_to_offset(index),
                    Err(BufferError::IndexPending)
                ) || matches!(
                    buffer.line_to_offset(index.saturating_add(1)),
                    Err(BufferError::IndexPending)
                );
                if !is_pending {
                    if index >= known_total {
                        break;
                    }
                    return read_line_slice(
                        buffer,
                        index,
                        window.start_col,
                        window.max_cols,
                        window.cursor_offset,
                    )
                    .map(|slice| {
                        out.push((index, slice));
                        out
                    });
                }
                let lines = match &head_lines {
                    Some(existing) => existing,
                    None => {
                        let scanned = scan_head_lines(buffer, requested_end)?;
                        head_lines.insert(scanned)
                    }
                };
                if let Some((start_byte, _, text)) = lines.get(index as usize) {
                    let slice = slice_from_head_line(*start_byte, text, window.start_col, window.max_cols);
                    out.push((index, slice));
                } else {
                    break;
                }
            }
        }
    }
    Ok(out)
}

/// Scans at most `MAX_BOUNDED_WINDOW_BYTES` from byte 0 into `(start_byte, end_byte, text)` rows.
fn scan_head_lines(
    buffer: &TextBuffer,
    max_lines: u64,
) -> Result<Vec<(u64, u64, String)>, String> {
    let read_len = buffer.len().min(MAX_BOUNDED_WINDOW_BYTES as u64);
    if read_len == 0 {
        return Ok(vec![(0, 0, String::new())]);
    }
    let bytes = buffer
        .read_range(ByteOffset::ZERO, ByteOffset(read_len))
        .map_err(|error| format!("head preview read failed: {error}"))?;
    let mut rows = Vec::new();
    let mut line_start = 0_usize;
    let mut i = 0_usize;
    let target = usize::try_from(max_lines).unwrap_or(usize::MAX);
    while i < bytes.len() && rows.len() < target {
        match bytes[i] {
            b'\r' => {
                let text = lossy_line_prefix(&bytes[line_start..i]);
                rows.push((line_start as u64, i as u64, text));
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
                line_start = i;
            }
            b'\n' => {
                let text = lossy_line_prefix(&bytes[line_start..i]);
                rows.push((line_start as u64, i as u64, text));
                i += 1;
                line_start = i;
            }
            _ => i += 1,
        }
    }
    if rows.len() < target && line_start < bytes.len() {
        let end = trim_trailing_utf8_incomplete(&bytes[line_start..]);
        let text = lossy_line_prefix(&bytes[line_start..line_start + end]);
        rows.push((line_start as u64, (line_start + end) as u64, text));
    }
    if rows.is_empty() {
        rows.push((0, 0, String::new()));
    }
    Ok(rows)
}

fn lossy_line_prefix(bytes: &[u8]) -> String {
    let cap = bytes.len().min(MAX_LINE_SLICE_BYTES);
    let trimmed = &bytes[..trim_trailing_utf8_incomplete(&bytes[..cap])];
    String::from_utf8_lossy(trimmed).into_owned()
}

fn trim_trailing_utf8_incomplete(bytes: &[u8]) -> usize {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(error) if error.error_len().is_none() => error.valid_up_to(),
        Err(_) => bytes.len(),
    }
}

fn slice_from_head_line(
    start_byte: u64,
    text: &str,
    start_col: usize,
    max_cols: usize,
) -> LineSlice {
    if start_col == 0 && text.len() <= MAX_LINE_SLICE_BYTES {
        return LineSlice {
            text: text.to_owned(),
            slice_applied: false,
            slice_start_byte: start_byte,
            slice_start_col: 0,
        };
    }
    let byte_start = text
        .char_indices()
        .nth(start_col)
        .map_or(text.len(), |(idx, _)| idx);
    let max_bytes = max_cols.saturating_mul(8).clamp(512, MAX_LINE_SLICE_BYTES);
    let raw_end = byte_start.saturating_add(max_bytes).min(text.len());
    let mut byte_end = raw_end;
    while byte_end > byte_start && !text.is_char_boundary(byte_end) {
        byte_end -= 1;
    }
    LineSlice {
        text: text[byte_start..byte_end].to_owned(),
        slice_applied: byte_start > 0 || byte_end < text.len(),
        slice_start_byte: start_byte.saturating_add(byte_start as u64),
        slice_start_col: start_col,
    }
}
