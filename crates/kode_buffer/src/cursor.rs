// @author kongweiguang

//! Revision-bound multi-cursor sets and rectangular selection construction.

use crate::buffer::piece_table::PieceTable;
use crate::{BufferError, ByteOffset, CursorSelection, DocumentRevision};

/// Sorted, merged selections tied to one immutable document revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionSet {
    revision: DocumentRevision,
    selections: Vec<CursorSelection>,
}

impl SelectionSet {
    /// Validates selections against a piece table, sorts them, and merges touching ranges.
    pub fn new(
        revision: DocumentRevision,
        mut selections: Vec<CursorSelection>,
        table: &PieceTable,
    ) -> Result<Self, BufferError> {
        for selection in &selections {
            selection.validate(ByteOffset(table.len()))?;
            if !table.is_boundary(selection.anchor())? {
                return Err(BufferError::InvalidUtf8Boundary {
                    offset: selection.anchor(),
                });
            }
            if !table.is_boundary(selection.head())? {
                return Err(BufferError::InvalidUtf8Boundary {
                    offset: selection.head(),
                });
            }
        }
        selections.sort_by_key(|selection| (selection.min_byte(), selection.max_byte()));
        let mut normalized: Vec<CursorSelection> = Vec::with_capacity(selections.len());
        for selection in selections {
            if let Some(last) = normalized.last_mut()
                && selection.min_byte() <= last.max_byte()
            {
                *last = CursorSelection::new(
                    last.min_byte(),
                    last.max_byte().max(selection.max_byte()),
                );
                continue;
            }
            normalized.push(selection);
        }
        Ok(Self {
            revision,
            selections: normalized,
        })
    }

    /// Creates a single-caret selection set at the start of a document.
    #[must_use]
    pub fn caret(revision: DocumentRevision) -> Self {
        Self {
            revision,
            selections: vec![CursorSelection::caret(ByteOffset::ZERO)],
        }
    }

    /// Returns the revision used to validate this selection set.
    #[must_use]
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Returns normalized selections in ascending byte order.
    #[must_use]
    pub fn selections(&self) -> &[CursorSelection] {
        &self.selections
    }

    /// Returns whether the set contains no cursors.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.selections.is_empty()
    }

    /// Builds one rectangular selection per logical line using UTF-16 columns.
    pub fn rectangular(
        revision: DocumentRevision,
        table: &PieceTable,
        first_line: u64,
        last_line: u64,
        first_column: u64,
        last_column: u64,
    ) -> Result<Self, BufferError> {
        let start_line = first_line.min(last_line);
        let end_line = first_line.max(last_line);
        let start_column = first_column.min(last_column);
        let end_column = first_column.max(last_column);
        let mut selections = Vec::new();
        for line in start_line..=end_line {
            let anchor = table.line_utf16_to_offset(line, start_column)?;
            let head = table.line_utf16_to_offset(line, end_column)?;
            selections.push(CursorSelection::new(anchor, head));
        }
        Self::new(revision, selections, table)
    }

    /// Rejects a set created for a different document revision.
    pub fn validate_revision(&self, actual: DocumentRevision) -> Result<(), BufferError> {
        if self.revision == actual {
            Ok(())
        } else {
            Err(BufferError::StaleRevision {
                expected: self.revision,
                actual,
            })
        }
    }
}
