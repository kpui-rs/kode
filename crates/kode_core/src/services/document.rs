// @author kongweiguang
#![deny(unsafe_code)]

//! Immutable document snapshots and authoritative workbench document ownership.

mod close;
mod registry;
mod save;

pub use close::{CloseBlocker, CloseBlockerCategory, CloseNegotiationReport};
pub use registry::{
    DocumentEntry, DocumentRegistry, DocumentRegistryError, OpenDocument, ResourceId, ResourceKey,
    ViewEntry, ViewId,
};
pub use save::{SaveAbortReason, SaveStatus, SaveStatusRecord};

use std::ops::Range;
use std::sync::Arc;

use super::identity::DocumentId;
use super::workspace_uri::WorkspaceUri;

/// A valid half-open byte range whose boundaries lie on UTF-8 scalar boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf8Slice {
    start: usize,
    end: usize,
}

impl Utf8Slice {
    /// Creates a checked slice for the supplied UTF-8 text.
    pub fn new(text: &str, start: usize, end: usize) -> Result<Self, Utf8SliceError> {
        if start > end || end > text.len() {
            return Err(Utf8SliceError::OutOfBounds);
        }
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return Err(Utf8SliceError::NotCharBoundary);
        }
        Ok(Self { start, end })
    }

    /// Returns the inclusive start byte offset.
    #[must_use]
    pub const fn start(self) -> usize {
        self.start
    }

    /// Returns the exclusive end byte offset.
    #[must_use]
    pub const fn end(self) -> usize {
        self.end
    }

    /// Returns the half-open byte range.
    #[must_use]
    pub fn range(self) -> Range<usize> {
        self.start..self.end
    }
}

/// Failure to construct a UTF-8 byte slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Utf8SliceError {
    /// The requested range is reversed or exceeds the text length.
    OutOfBounds,
    /// A range endpoint splits a UTF-8 scalar value.
    NotCharBoundary,
}

/// An immutable text snapshot identified by document and source generations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentSnapshot {
    document_id: DocumentId,
    revision: u64,
    source_generation: u64,
    uri: WorkspaceUri,
    text: Arc<str>,
}

impl DocumentSnapshot {
    /// Creates an immutable snapshot from an already validated URI and UTF-8 text.
    #[must_use]
    pub fn new(
        document_id: DocumentId,
        revision: u64,
        source_generation: u64,
        uri: WorkspaceUri,
        text: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            document_id,
            revision,
            source_generation,
            uri,
            text: text.into(),
        }
    }

    /// Returns the persistent document identity.
    #[must_use]
    pub const fn document_id(&self) -> DocumentId {
        self.document_id
    }

    /// Returns the monotonically increasing document revision.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the backing source generation captured by this snapshot.
    #[must_use]
    pub const fn source_generation(&self) -> u64 {
        self.source_generation
    }

    /// Returns the validated workspace URI.
    #[must_use]
    pub fn uri(&self) -> &WorkspaceUri {
        &self.uri
    }

    /// Returns the immutable UTF-8 source text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Creates checked UTF-8 slice metadata bound to this snapshot.
    pub fn slice(&self, start: usize, end: usize) -> Result<Utf8Slice, Utf8SliceError> {
        Utf8Slice::new(&self.text, start, end)
    }

    /// Returns the source text for metadata previously checked against this snapshot.
    #[must_use]
    pub fn text_for(&self, slice: Utf8Slice) -> Option<&str> {
        self.text.get(slice.range())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms revisions and UTF-8 slice metadata remain bound to one snapshot.
    #[test]
    fn snapshot_checks_utf8_slice_boundaries() {
        let uri = match WorkspaceUri::parse("file:///repo/a.rs") {
            Ok(uri) => uri,
            Err(error) => panic!("unexpected URI error: {error:?}"),
        };
        let snapshot = DocumentSnapshot::new(DocumentId::new(7), 4, 2, uri, "aλz");
        let slice = snapshot.slice(1, 3);
        assert!(matches!(slice, Ok(slice) if snapshot.text_for(slice) == Some("λ")));
        assert_eq!(snapshot.slice(2, 3), Err(Utf8SliceError::NotCharBoundary));
        assert_eq!(snapshot.revision(), 4);
        assert_eq!(snapshot.source_generation(), 2);
    }
}
