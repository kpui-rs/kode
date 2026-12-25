// @author kongweiguang
#![deny(unsafe_code)]

//! Freshness-checked LSP request tickets preventing stale responses from mutating UI state.

use kode_core::services::DocumentId;

use crate::stamp::AnalysisStamp;

/// Immutable correlation token attached to one outbound LSP request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RequestTicket {
    /// Monotonic request identifier.
    pub id: u64,
    /// Document that originated the request.
    pub doc_id: DocumentId,
    /// Monotonic LSP document version (`didOpen` / `didChange`).
    pub doc_version: i32,
    /// Analysis stamp pairing grammar and content generations.
    pub stamp: AnalysisStamp,
}

impl RequestTicket {
    /// Constructs a new correlation ticket.
    #[must_use]
    pub const fn new(
        id: u64,
        doc_id: DocumentId,
        doc_version: i32,
        stamp: AnalysisStamp,
    ) -> Self {
        Self {
            id,
            doc_id,
            doc_version,
            stamp,
        }
    }

    /// Returns `true` strictly when document identity, version, and analysis stamp all match.
    #[must_use]
    pub fn is_fresh(
        self,
        current_doc_id: DocumentId,
        current_version: i32,
        current_stamp: AnalysisStamp,
    ) -> bool {
        self.doc_id == current_doc_id
            && self.doc_version == current_version
            && self.stamp == current_stamp
    }
}
