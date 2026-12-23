// @author kongweiguang

//! Bounded document sources and line-relative reads for the editor view.

use crate::{MAX_LINE_SLICE_BYTES, SyntaxError, SyntaxSource};
use kode_buffer::{BufferError, ByteOffset, TextBuffer};
use std::fmt;
use std::sync::Arc;

/// Read-only text access used by viewport rendering and background syntax work.
pub trait EditorTextSource: SyntaxSource + fmt::Debug {
    /// Checks a document byte offset against the source's UTF-8 boundary index.
    fn is_boundary(&self, offset: ByteOffset) -> Result<bool, SyntaxError>;
}

impl EditorTextSource for TextBuffer {
    /// Delegates boundary validation to the piece-table source.
    fn is_boundary(&self, offset: ByteOffset) -> Result<bool, SyntaxError> {
        Self::is_boundary(self, offset).map_err(SyntaxError::Source)
    }
}

/// Shared read-only document handle; the source may be a piece table or a paged file buffer.
#[derive(Clone)]
pub struct EditorDocument {
    pub(super) source: Arc<dyn EditorTextSource>,
    file_name: Arc<str>,
}

impl fmt::Debug for EditorDocument {
    /// Reports source identity metadata without materializing document contents.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditorDocument")
            .field("file_name", &self.file_name)
            .field("revision", &self.revision())
            .field("line_count", &self.line_count())
            .field("byte_len", &self.byte_len())
            .finish()
    }
}

impl EditorDocument {
    /// Wraps an existing buffer without copying its contents.
    #[must_use]
    pub fn from_buffer(buffer: TextBuffer, file_name: impl Into<Arc<str>>) -> Self {
        Self {
            source: Arc::new(buffer),
            file_name: file_name.into(),
        }
    }

    /// Wraps a shared buffer for callers that retain the editing owner.
    #[must_use]
    pub fn from_shared_buffer(buffer: Arc<TextBuffer>, file_name: impl Into<Arc<str>>) -> Self {
        Self {
            source: buffer,
            file_name: file_name.into(),
        }
    }

    /// Creates an in-memory `kode_buffer` source from UTF-8 text.
    pub fn from_text(file_name: impl Into<Arc<str>>, text: &str) -> Result<Self, ViewError> {
        let buffer = TextBuffer::new(text).map_err(ViewError::Buffer)?;
        Ok(Self::from_buffer(buffer, file_name))
    }

    /// Returns the source revision without materializing text.
    #[must_use]
    pub fn revision(&self) -> kode_buffer::DocumentRevision {
        self.source.revision()
    }

    /// Returns the physical line count without materializing text.
    #[must_use]
    pub fn line_count(&self) -> u64 {
        self.source.line_count()
    }

    /// Returns the document's 64-bit byte length.
    #[must_use]
    pub fn byte_len(&self) -> u64 {
        self.source.byte_len()
    }

    /// Returns the file name used for deterministic syntax-language lookup.
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// Returns one line's content range without its line break.
    pub fn line_range(&self, line: u64) -> Result<(ByteOffset, ByteOffset), ViewError> {
        self.source.line_range(line).map_err(ViewError::Syntax)
    }

    /// Copies at most 64 KiB from a line and returns the actual absolute fragment base.
    pub fn read_line_window(
        &self,
        line: u64,
        byte_offset: u64,
        max_bytes: u64,
    ) -> Result<LineWindow, ViewError> {
        let (line_start, line_end) = self.line_range(line)?;
        let mut start = line_start
            .checked_add(byte_offset)
            .ok_or(ViewError::OffsetOverflow)?
            .min(line_end);
        for _ in 0..4 {
            if start == line_start || self.source.is_boundary(start)? {
                break;
            }
            start = start.checked_sub(1).ok_or(ViewError::OffsetOverflow)?;
        }
        let mut end = ByteOffset(
            start
                .0
                .saturating_add(max_bytes.min(MAX_LINE_SLICE_BYTES))
                .min(line_end.0),
        );
        for _ in 0..4 {
            if end == line_end || self.source.is_boundary(end)? {
                break;
            }
            end = end.checked_sub(1).ok_or(ViewError::OffsetOverflow)?;
        }
        let bytes = self.source.read_range(start, end)?;
        let text = String::from_utf8(bytes).map_err(|_| ViewError::InvalidUtf8(start))?;
        Ok(LineWindow { base: start, text })
    }

    /// Hashes a full logical line in bounded reads for sparse row-identity reconciliation.
    pub(super) fn line_fingerprint(&self, line: u64) -> Result<u64, ViewError> {
        let (start, end) = self.line_range(line)?;
        let mut cursor = start;
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        while cursor < end {
            let next = ByteOffset(cursor.0.saturating_add(MAX_LINE_SLICE_BYTES).min(end.0));
            let bytes = self.source.read_range(cursor, next)?;
            if bytes.is_empty() {
                return Err(ViewError::InvalidUtf8(cursor));
            }
            for byte in bytes {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            cursor = next;
        }
        Ok(hash)
    }

    /// Finds a physical line and byte column for a 64-bit document offset in logarithmic time.
    pub fn line_column(&self, offset: ByteOffset) -> Result<(u64, u64), ViewError> {
        if self.line_count() == 0 {
            return Err(ViewError::LineOutOfBounds(0));
        }
        let target = offset.0.min(self.byte_len());
        let mut low = 0_u64;
        let mut high = self.line_count();
        while low + 1 < high {
            let middle = low + (high - low) / 2;
            let (base, _) = self.line_range(middle)?;
            if base.0 <= target {
                low = middle;
            } else {
                high = middle;
            }
        }
        let (base, end) = self.line_range(low)?;
        Ok((
            low,
            target
                .saturating_sub(base.0)
                .min(end.0.saturating_sub(base.0)),
        ))
    }
}

/// One bounded UTF-8 line window paired with its 64-bit document coordinate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineWindow {
    base: ByteOffset,
    text: String,
}

impl LineWindow {
    /// Returns the absolute byte offset of the first byte in this window.
    #[must_use]
    pub const fn base(&self) -> ByteOffset {
        self.base
    }

    /// Returns the copied UTF-8 text in this bounded window.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Failure raised while building a source projection or copying a viewport text window.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewError {
    /// A `kode_buffer` source operation failed.
    Buffer(BufferError),
    /// A syntax source operation failed.
    Syntax(SyntaxError),
    /// The requested physical line is outside the document.
    LineOutOfBounds(u64),
    /// A source range contained invalid UTF-8.
    InvalidUtf8(ByteOffset),
    /// The projected row count exceeds the supported virtual-index range.
    RowCountOverflow,
    /// A 64-bit source coordinate overflowed.
    OffsetOverflow,
}

impl From<SyntaxError> for ViewError {
    /// Preserves source and coordinate errors at the view boundary.
    fn from(error: SyntaxError) -> Self {
        Self::Syntax(error)
    }
}
