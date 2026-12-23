// @author kongweiguang

//! Bounded source reads shared by syntax workers and editor documents.

use kode_buffer::{BufferError, ByteOffset, DocumentRevision, TextBuffer};

/// Read-only, bounded line access required by the syntax worker.
pub trait SyntaxSource {
    /// Returns the source's current document revision.
    fn revision(&self) -> DocumentRevision;
    /// Returns the 64-bit document byte length.
    fn byte_len(&self) -> u64;

    /// Returns the logical physical-line count.
    fn line_count(&self) -> u64;
    /// Returns a line's absolute byte range without its CR/LF terminator.
    fn line_range(&self, line: u64) -> Result<(ByteOffset, ByteOffset), SyntaxError>;
    /// Copies a bounded absolute byte range.
    fn read_range(&self, start: ByteOffset, end: ByteOffset) -> Result<Vec<u8>, SyntaxError>;
}

impl SyntaxSource for TextBuffer {
    /// Returns the buffer's current monotonic revision.
    fn revision(&self) -> DocumentRevision {
        Self::revision(self)
    }

    /// Returns the buffer's 64-bit byte length without reading its contents.
    fn byte_len(&self) -> u64 {
        Self::len(self)
    }

    /// Returns the buffer's logical line count.
    fn line_count(&self) -> u64 {
        Self::line_count(self)
    }

    /// Resolves a logical line to content bytes, excluding its line terminator.
    fn line_range(&self, line: u64) -> Result<(ByteOffset, ByteOffset), SyntaxError> {
        let count = Self::line_count(self);
        if line >= count {
            return Err(SyntaxError::LineOutOfBounds(line));
        }
        let start = Self::line_to_offset(self, line)?;
        let mut end = if line + 1 < count {
            Self::line_to_offset(self, line + 1)?
        } else {
            ByteOffset(Self::len(self))
        };
        let tail_start = ByteOffset(end.0.saturating_sub(2).max(start.0));
        let tail = Self::read_range(self, tail_start, end)?;
        if tail.ends_with(b"\r\n") {
            end = ByteOffset(end.0.saturating_sub(2));
        } else if tail.ends_with(b"\n") || tail.ends_with(b"\r") {
            end = ByteOffset(end.0.saturating_sub(1));
        }
        Ok((start, end))
    }

    /// Copies a source range without materializing the rest of a large document.
    fn read_range(&self, start: ByteOffset, end: ByteOffset) -> Result<Vec<u8>, SyntaxError> {
        Self::read_range(self, start, end).map_err(SyntaxError::Source)
    }
}

/// Recoverable failure from source reads, line lookup, or UTF-8 boundary validation.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntaxError {
    /// The underlying `kode_buffer` rejected a read or line lookup.
    Source(BufferError),
    /// The requested line is outside the current document.
    LineOutOfBounds(u64),
    /// Source bytes are not valid UTF-8 at the requested absolute position.
    InvalidUtf8(ByteOffset),
    /// A source returned no bytes before its declared line end.
    EmptySourceRead(ByteOffset),
    /// A source or line coordinate exceeded the 64-bit document domain.
    OffsetOverflow,
    /// The source revision advanced before a syntax result could be published.
    StaleRevision,
    /// One bounded slice could not admit a complete token fragment within its output cap.
    OutputBudgetExceeded,
}

impl From<BufferError> for SyntaxError {
    /// Preserves the structured buffer error at the syntax boundary.
    fn from(error: BufferError) -> Self {
        Self::Source(error)
    }
}
