// @author kongweiguang
#![deny(unsafe_code)]

//! Full LSP publication identity layered on the shared core analysis stamp.

use kode_core::services::{AnalysisStamp as CoreAnalysisStamp, DocumentId};

use crate::position::PositionEncodingKind;

/// Complete freshness identity for a language-server result or notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AnalysisStamp {
    /// Persistent document identity from `kode_core`.
    pub document_id: DocumentId,
    /// Exact document revision that produced this request.
    pub revision: u64,
    /// Language configuration revision used to interpret the document.
    pub language_revision: u64,
    /// LSP process generation that owns the request.
    pub server_generation: u64,
    /// Position encoding used to convert request and response coordinates.
    pub position_encoding: PositionEncodingKind,
    core: CoreAnalysisStamp,
}

impl AnalysisStamp {
    /// Builds a transport stamp while retaining the shared core stamp identity.
    #[must_use]
    pub const fn new(
        document_id: DocumentId,
        revision: u64,
        source_generation: u64,
        provider_generation: u64,
        language_revision: u64,
        server_generation: u64,
        position_encoding: PositionEncodingKind,
    ) -> Self {
        Self {
            document_id,
            revision,
            language_revision,
            server_generation,
            position_encoding,
            core: CoreAnalysisStamp {
                document_id,
                revision,
                source_generation,
                provider_generation,
            },
        }
    }

    /// Returns the common document/source/provider identity used by core services.
    #[must_use]
    pub const fn core_stamp(self) -> CoreAnalysisStamp {
        self.core
    }
}
