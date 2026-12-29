// @author kongweiguang
#![deny(unsafe_code)]

//! Immutable copy-on-write snapshot handle over a `PieceTable` root.

use super::tree::{Link, node_summary, read_node};
use crate::{ByteOffset, PieceSummary};

/// Immutable copy-on-write tree root retained across later table edits.
#[derive(Clone, Debug)]
pub struct PieceTreeSnapshot {
    pub(super) root: Link,
}

impl PieceTreeSnapshot {
    /// Returns the byte length held by this immutable root.
    #[must_use]
    pub fn len(&self) -> u64 {
        node_summary(&self.root).bytes()
    }

    /// Returns whether this snapshot contains no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the cached summary, including its exactness state.
    #[must_use]
    pub fn summary(&self) -> PieceSummary {
        node_summary(&self.root)
    }

    /// Copies a snapshot range without observing subsequent edits.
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
}
