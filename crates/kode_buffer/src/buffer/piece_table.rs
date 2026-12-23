// @author kongweiguang

//! Balanced piece tree with aggregate summaries and short local scans.

use std::fmt;
use std::sync::Arc;

use crate::buffer::source::BackingSource;
use crate::{ByteOffset, PieceSummary};

mod append;
mod tree;
use append::{AppendSource, MemorySource};
use tree::{
    INDEX_LIMIT_BYTES, Link, Node, Piece, PieceIndex, merge, node_summary, query_node, read_node,
    split,
};

/// Exact line and column coordinates for a UTF-8 byte offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinePosition {
    /// Zero-based logical line number.
    pub line: u64,
    /// Zero-based byte column excluding the line terminator.
    pub byte_column: u64,
    /// Zero-based UTF-16 column excluding the line terminator.
    pub utf16_column: u64,
}

/// Append-only text pieces over one immutable source and one append buffer.
#[derive(Debug)]
pub struct PieceTable {
    root: Link,
    add: Arc<AppendSource>,
}

impl PieceTable {
    /// Creates an empty piece table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            root: None,
            add: Arc::new(AppendSource::default()),
        }
    }

    /// Creates a table over an immutable source.
    pub fn from_source(source: Arc<dyn BackingSource>) -> std::io::Result<Self> {
        let len = source.len();
        let add = Arc::new(AppendSource::default());
        let root = if len == 0 {
            None
        } else {
            let index = if len <= INDEX_LIMIT_BYTES {
                Some(Arc::new(PieceIndex::build(Arc::clone(&source))?))
            } else {
                None
            };
            let piece = Piece {
                source,
                start: 0,
                len,
                index,
            };
            Some(Box::new(Node::new(piece)?))
        };
        Ok(Self { root, add })
    }

    /// Creates a table from UTF-8 text.
    pub fn from_text(text: &str) -> std::io::Result<Self> {
        let source: Arc<dyn BackingSource> = Arc::new(MemorySource::new(text.as_bytes().to_vec()));
        Self::from_source(source)
    }

    /// Returns the document byte length.
    #[must_use]
    pub fn len(&self) -> u64 {
        node_summary(&self.root).bytes()
    }

    /// Returns whether the document has no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the whole-document aggregate summary.
    #[must_use]
    pub fn summary(&self) -> PieceSummary {
        node_summary(&self.root)
    }

    /// Reads a byte interval into a newly allocated vector.
    pub fn read_range(
        &self,
        start: ByteOffset,
        end: ByteOffset,
    ) -> Result<Vec<u8>, crate::BufferError> {
        if start.0 > end.0 || end.0 > self.len() {
            return Err(crate::BufferError::SelectionOutOfBounds {
                offset: end,
                doc_len: ByteOffset(self.len()),
            });
        }
        let size =
            usize::try_from(end.0 - start.0).map_err(|_| crate::BufferError::OffsetOverflow)?;
        let mut output = Vec::with_capacity(size);
        read_node(&self.root, start.0, end.0, &mut output)
            .map_err(|_| crate::BufferError::IoFailure)?;
        if output.len() != size {
            return Err(crate::BufferError::IoFailure);
        }
        Ok(output)
    }

    /// Materializes the current document as UTF-8 text.
    pub fn read_text(&self) -> Result<String, crate::BufferError> {
        let bytes = self.read_range(ByteOffset::ZERO, ByteOffset(self.len()))?;
        String::from_utf8(bytes).map_err(|_| crate::BufferError::InvalidText)
    }

    /// Checks whether an absolute byte offset is a UTF-8 scalar boundary.
    pub fn is_boundary(&self, offset: ByteOffset) -> Result<bool, crate::BufferError> {
        if offset.0 > self.len() {
            return Ok(false);
        }
        if offset.0 == 0 || offset.0 == self.len() {
            return Ok(true);
        }
        let byte = self.read_range(offset, ByteOffset(offset.0 + 1))?;
        Ok(byte
            .first()
            .is_some_and(|value| value & 0b1100_0000 != 0b1000_0000))
    }

    /// Atomically replaces a validated UTF-8 range and returns the removed text.
    pub fn replace(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        inserted: &str,
    ) -> Result<String, crate::BufferError> {
        if start.0 > end.0 || end.0 > self.len() {
            return Err(crate::BufferError::SelectionOutOfBounds {
                offset: end,
                doc_len: ByteOffset(self.len()),
            });
        }
        if !self.is_boundary(start)? {
            return Err(crate::BufferError::InvalidUtf8Boundary { offset: start });
        }
        if !self.is_boundary(end)? {
            return Err(crate::BufferError::InvalidUtf8Boundary { offset: end });
        }
        let removed = String::from_utf8(self.read_range(start, end)?)
            .map_err(|_| crate::BufferError::InvalidText)?;
        let root = self.root.take();
        let (left, rest) = split(root, start.0).map_err(|_| crate::BufferError::IoFailure)?;
        let (_, right) = split(rest, end.0 - start.0).map_err(|_| crate::BufferError::IoFailure)?;
        let middle = if inserted.is_empty() {
            None
        } else {
            let source_start = self
                .add
                .append(inserted.as_bytes())
                .map_err(|_| crate::BufferError::IoFailure)?;
            let piece = Piece {
                source: self.add.clone(),
                start: source_start,
                len: inserted.len() as u64,
                index: None,
            };
            Some(Box::new(
                Node::new(piece).map_err(|_| crate::BufferError::IoFailure)?,
            ))
        };
        self.root = merge(
            merge(left, middle).map_err(|_| crate::BufferError::IoFailure)?,
            right,
        )
        .map_err(|_| crate::BufferError::IoFailure)?;
        Ok(removed)
    }

    /// Returns the line, byte column, and UTF-16 column for a document offset.
    pub fn offset_to_line_col(
        &self,
        offset: ByteOffset,
    ) -> Result<LinePosition, crate::BufferError> {
        if offset.0 > self.len() {
            return Err(crate::BufferError::SelectionOutOfBounds {
                offset,
                doc_len: ByteOffset(self.len()),
            });
        }
        if !self.is_boundary(offset)? {
            return Err(crate::BufferError::InvalidUtf8Boundary { offset });
        }
        let mut effective = offset.0;
        if effective > 0 && effective < self.len() {
            let around = self.read_range(ByteOffset(effective - 1), ByteOffset(effective + 1))?;
            if around == b"\r\n" {
                effective -= 1;
            }
        }
        let prefix = self.range_summary(0, effective)?;
        let line = prefix.line_breaks();
        let line_start = self.line_to_offset(line)?.0;
        let column_summary = self.range_summary(line_start, effective)?;
        Ok(LinePosition {
            line,
            byte_column: effective - line_start,
            utf16_column: column_summary.utf16_units(),
        })
    }

    /// Returns the byte offset at the start of a zero-based logical line.
    pub fn line_to_offset(&self, line: u64) -> Result<ByteOffset, crate::BufferError> {
        if line == 0 {
            return Ok(ByteOffset::ZERO);
        }
        if line > self.summary().line_breaks() {
            return Err(crate::BufferError::SelectionOutOfBounds {
                offset: ByteOffset(line),
                doc_len: ByteOffset(self.summary().line_breaks()),
            });
        }
        let mut low = 0_u64;
        let mut high = self.len();
        while low < high {
            let mid = low + (high - low) / 2;
            let boundary = self.floor_boundary(mid)?;
            if self.range_summary(0, boundary)?.line_breaks() >= line {
                high = boundary;
            } else {
                low = self.next_boundary(boundary)?;
            }
        }
        let mut start = low;
        if start < self.len() && start > 0 {
            let pair = self.read_range(
                ByteOffset(start - 1),
                ByteOffset((start + 1).min(self.len())),
            )?;
            if pair == b"\r\n" {
                start += 1;
            }
        }
        Ok(ByteOffset(start))
    }

    /// Converts a zero-based line and UTF-16 column to a UTF-8 byte offset.
    pub fn line_utf16_to_offset(
        &self,
        line: u64,
        column: u64,
    ) -> Result<ByteOffset, crate::BufferError> {
        let start = self.line_to_offset(line)?.0;
        let mut low = start;
        let mut high = self.len();
        while low < high {
            let mid = low + (high - low) / 2;
            let boundary = self.floor_boundary(mid)?;
            let summary = self.range_summary(start, boundary)?;
            if summary.line_breaks() > 0 || summary.utf16_units() >= column {
                high = boundary;
            } else {
                low = self.next_boundary(boundary)?;
            }
        }
        let mut line_end = low;
        if line_end > start {
            let previous = self.read_range(ByteOffset(line_end - 1), ByteOffset(line_end))?;
            if previous == b"\r" || previous == b"\n" {
                line_end -= 1;
            }
        }
        let line_units = self.range_summary(start, line_end)?.utf16_units();
        if column >= line_units {
            return Ok(ByteOffset(line_end));
        }
        let mut left = start;
        let mut right = line_end;
        while left < right {
            let mid = left + (right - left) / 2;
            let boundary = self.floor_boundary(mid)?;
            let units = self.range_summary(start, boundary)?.utf16_units();
            if units >= column {
                right = boundary;
            } else {
                left = self.next_boundary(boundary)?;
            }
        }
        Ok(ByteOffset(left))
    }

    fn floor_boundary(&self, mut offset: u64) -> Result<u64, crate::BufferError> {
        while offset > 0 && !self.is_boundary(ByteOffset(offset))? {
            offset -= 1;
        }
        Ok(offset)
    }

    fn next_boundary(&self, offset: u64) -> Result<u64, crate::BufferError> {
        if offset >= self.len() {
            return Ok(self.len());
        }
        let byte = self
            .read_range(ByteOffset(offset), ByteOffset(offset + 1))?
            .first()
            .copied()
            .ok_or(crate::BufferError::IoFailure)?;
        let width = if byte < 0x80 {
            1
        } else if byte & 0b1110_0000 == 0b1100_0000 {
            2
        } else if byte & 0b1111_0000 == 0b1110_0000 {
            3
        } else {
            4
        };
        Ok((offset + width).min(self.len()))
    }

    /// Returns an aggregate summary for an absolute byte interval.
    pub fn range_summary(&self, start: u64, end: u64) -> Result<PieceSummary, crate::BufferError> {
        if start > end || end > self.len() {
            return Err(crate::BufferError::SelectionOutOfBounds {
                offset: ByteOffset(end),
                doc_len: ByteOffset(self.len()),
            });
        }
        query_node(&self.root, start, end).map_err(|_| crate::BufferError::IoFailure)
    }
}

impl Default for PieceTable {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for LinePosition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.line + 1, self.byte_column + 1)
    }
}
