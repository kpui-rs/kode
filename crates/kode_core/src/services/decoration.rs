// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded, revision-stamped decoration provider contract.

use super::document::{DocumentSnapshot, Utf8Slice};
use super::identity::DocumentId;

/// A visual decoration over one checked UTF-8 byte span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorationSpan {
    /// Source range in the stamped snapshot.
    pub range: Utf8Slice,
    /// Host palette slot requested by the provider.
    pub style_token: u32,
    /// Stable provider-local decoration kind.
    pub kind: u16,
}

/// A bounded decoration result tied to one document revision and provider generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorationBatch {
    document_id: DocumentId,
    revision: u64,
    generation: u64,
    spans: Vec<DecorationSpan>,
}

impl DecorationBatch {
    /// Creates a batch only when its count is within the caller-provided host limit.
    pub fn new(
        document_id: DocumentId,
        revision: u64,
        generation: u64,
        spans: Vec<DecorationSpan>,
        limit: usize,
    ) -> Result<Self, DecorationError> {
        if spans.len() > limit {
            return Err(DecorationError::LimitExceeded);
        }
        Ok(Self {
            document_id,
            revision,
            generation,
            spans,
        })
    }

    /// Returns the document identity stamped on this batch.
    #[must_use]
    pub const fn document_id(&self) -> DocumentId {
        self.document_id
    }

    /// Returns the document revision stamped on this batch.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the provider generation stamped on this batch.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns all bounded spans in provider order.
    #[must_use]
    pub fn spans(&self) -> &[DecorationSpan] {
        &self.spans
    }
}

/// Decoration provider output failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecorationError {
    /// The provider returned more spans than the host requested.
    LimitExceeded,
}

/// Supplies bounded decorations for an immutable document snapshot.
pub trait DecorationProvider: core::fmt::Debug + Send + Sync {
    /// Produces spans stamped to the supplied revision and capped at `limit`.
    fn provide(
        &self,
        snapshot: &DocumentSnapshot,
        generation: u64,
        limit: usize,
    ) -> Result<DecorationBatch, DecorationError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::workspace_uri::WorkspaceUri;

    #[derive(Debug)]
    struct OneDecoration;

    impl DecorationProvider for OneDecoration {
        /// Returns one span stamped from the supplied immutable snapshot.
        fn provide(
            &self,
            snapshot: &DocumentSnapshot,
            generation: u64,
            limit: usize,
        ) -> Result<DecorationBatch, DecorationError> {
            let range = match snapshot.slice(0, 1) {
                Ok(range) => range,
                Err(_) => return Err(DecorationError::LimitExceeded),
            };
            DecorationBatch::new(
                snapshot.document_id(),
                snapshot.revision(),
                generation,
                vec![DecorationSpan {
                    range,
                    style_token: 1,
                    kind: 2,
                }],
                limit,
            )
        }
    }

    /// Confirms decoration batches carry revision stamps and enforce their bound.
    #[test]
    fn provider_returns_bounded_revision_stamped_spans() {
        let uri = match WorkspaceUri::parse("file:///repo/a") {
            Ok(uri) => uri,
            Err(error) => panic!("unexpected URI error: {error:?}"),
        };
        let snapshot = DocumentSnapshot::new(DocumentId::new(4), 9, 2, uri, "x");
        let batch = OneDecoration.provide(&snapshot, 7, 1);
        assert!(matches!(batch, Ok(value) if value.revision() == 9 && value.generation() == 7));
        assert_eq!(
            OneDecoration.provide(&snapshot, 7, 0),
            Err(DecorationError::LimitExceeded)
        );
    }
}
