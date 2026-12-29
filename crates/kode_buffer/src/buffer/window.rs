// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded window slicing and single-transaction line-ending conversion for [`TextBuffer`].

use super::{LineEnding, TextBuffer};
use crate::{BufferError, BufferIoResult, ByteOffset, EditTransaction};

/// Hard ceiling for bounded positional window reads (`256 KiB`).
///
/// Prevents UI callers such as Quick Open, search previews, and folding scanners from ever
/// materializing multi-megabyte documents on the main thread.
pub const MAX_BOUNDED_WINDOW_BYTES: usize = 256 * 1024;

/// Prefix size inspected for binary NUL bytes (`8 KiB`).
pub const BINARY_PROBE_BYTES: usize = 8 * 1024;

impl TextBuffer {
    /// Copies at most `min(max_bytes, MAX_BOUNDED_WINDOW_BYTES)` ending on a UTF-8 boundary.
    ///
    /// Never materializes the whole document; safe for multi-gigabyte `PagedReadOnlyMmap` files.
    pub fn read_bounded_window(
        &self,
        start: ByteOffset,
        max_bytes: usize,
    ) -> BufferIoResult<Vec<u8>> {
        let doc_len = self.table.len();
        if start.0 > doc_len {
            return Err(BufferError::SelectionOutOfBounds {
                offset: start,
                doc_len: ByteOffset(doc_len),
            });
        }
        if start.0 == doc_len || max_bytes == 0 {
            return Ok(Vec::new());
        }
        let clamped = max_bytes.min(MAX_BOUNDED_WINDOW_BYTES) as u64;
        let mut end = start.0.saturating_add(clamped).min(doc_len);
        while end > start.0 && !self.table.is_boundary(ByteOffset(end))? {
            end -= 1;
        }
        if end == start.0 {
            return Ok(Vec::new());
        }
        self.table.read_range(start, ByteOffset(end))
    }

    /// Reads a bounded UTF-8 text window starting at `start` without calling `read_text()`.
    pub fn read_bounded_text_window(
        &self,
        start: ByteOffset,
        max_bytes: usize,
    ) -> BufferIoResult<String> {
        let bytes = self.read_bounded_window(start, max_bytes)?;
        String::from_utf8(bytes).map_err(|_| BufferError::InvalidText)
    }

    /// Reads a bounded UTF-8 window beginning at logical line `start_line`.
    pub fn read_line_window(
        &self,
        start_line: u64,
        max_bytes: usize,
    ) -> BufferIoResult<String> {
        let offset = self.table.line_to_offset(start_line)?;
        self.read_bounded_text_window(offset, max_bytes)
    }

    /// Returns a thread-safe job handle when background sparse indexing is still pending.
    #[must_use]
    pub fn sparse_index_job(&self) -> Option<super::index::seek::SparseIndexJob> {
        self.table.sparse_index_job()
    }

    /// Returns the logical line count, including progressive lines covered while indexing runs.
    #[must_use]
    pub fn line_count(&self) -> u64 {
        let summary = match self.table.resolve_summary() {
            crate::Resolution::Ready(summary) => summary,
            crate::Resolution::Pending(_) | crate::Resolution::Unavailable(_) => {
                if let Some(lines) = self.table.indexed_line_breaks() {
                    return lines.saturating_add(1);
                }
                self.table.summary()
            }
        };
        summary.line_breaks().saturating_add(1)
    }

    /// Normalizes all line terminators in the document to `target` as a single revision.
    ///
    /// Scans in bounded chunks first so already-uniform documents avoid full-file allocation.
    /// Returns `Ok(true)` when content or metadata changed, or `Ok(false)` when already uniform.
    pub fn convert_line_ending(&mut self, target: LineEnding) -> BufferIoResult<bool> {
        if self.metadata.binary_protected {
            return Err(BufferError::ContentProtected);
        }
        let content_changed = self.has_non_matching_line_ending(target)?;
        let meta_changed = self.metadata.line_ending != target;
        if !content_changed && !meta_changed {
            return Ok(false);
        }
        if content_changed {
            let raw = self.read_text()?;
            let normalized = normalize_line_endings(&raw, target);
            let doc_len = ByteOffset(self.len());
            let tx = EditTransaction::single(self.revision, ByteOffset::ZERO, doc_len, &normalized);
            self.apply_transaction(&tx)?;
        }
        if meta_changed {
            self.set_line_ending(target);
        }
        Ok(content_changed || meta_changed)
    }
}

/// Returns whether a prefix contains a NUL byte within the first `BINARY_PROBE_BYTES`.
#[must_use]
pub fn has_binary_nul_in_header(bytes: &[u8]) -> bool {
    let end = bytes.len().min(BINARY_PROBE_BYTES);
    bytes[..end].contains(&0)
}

/// Converts any mix of `CRLF`, `CR`, and `LF` terminators into `target`.
#[must_use]
pub fn normalize_line_endings(input: &str, target: LineEnding) -> String {
    let sep = target.as_str();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0_usize;
    let mut idx = 0_usize;
    while idx < bytes.len() {
        match bytes[idx] {
            b'\r' => {
                out.push_str(&input[cursor..idx]);
                out.push_str(sep);
                if bytes.get(idx + 1) == Some(&b'\n') {
                    idx += 2;
                } else {
                    idx += 1;
                }
                cursor = idx;
            }
            b'\n' => {
                out.push_str(&input[cursor..idx]);
                out.push_str(sep);
                idx += 1;
                cursor = idx;
            }
            _ => idx += 1,
        }
    }
    if cursor < input.len() {
        out.push_str(&input[cursor..]);
    }
    out
}
