// @author kongweiguang
#![deny(unsafe_code)]

//! Stamped language analysis and cooperative cancellation contract.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::document::DocumentSnapshot;
use super::identity::DocumentId;

/// Identity tuple that makes stale analysis results detectable at publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnalysisStamp {
    /// Target document identity.
    pub document_id: DocumentId,
    /// Target document revision.
    pub revision: u64,
    /// Backing source generation.
    pub source_generation: u64,
    /// Provider configuration generation.
    pub provider_generation: u64,
}

impl AnalysisStamp {
    /// Captures all revision identities from a snapshot and provider generation.
    #[must_use]
    pub const fn for_snapshot(snapshot: &DocumentSnapshot, provider_generation: u64) -> Self {
        Self {
            document_id: snapshot.document_id(),
            revision: snapshot.revision(),
            source_generation: snapshot.source_generation(),
            provider_generation,
        }
    }
}

/// Cooperative cancellation signal shared with one analysis request.
#[derive(Clone, Debug, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Marks the request cancelled; providers should check before and during work.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Returns a cancellation error when work should stop.
    pub fn check(&self) -> Result<(), LanguageError> {
        if self.is_cancelled() {
            Err(LanguageError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Minimal stamped result envelope for provider-specific analysis payloads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageResult {
    /// Stamp copied from the request that produced this result.
    pub stamp: AnalysisStamp,
    /// Provider-specific stable symbol identifiers.
    pub symbols: Vec<String>,
}

/// Analysis failure with explicit stale and cancellation outcomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageError {
    /// The host cancelled this request before publication.
    Cancelled,
    /// The request stamp does not describe the supplied document snapshot.
    StampMismatch,
    /// Provider analysis failed without a publishable result.
    Failed,
}

/// Computes language facts from immutable snapshots and honors cancellation.
pub trait LanguageProvider: core::fmt::Debug + Send + Sync {
    /// Analyzes one snapshot; providers must check cancellation before publishing.
    fn analyze(
        &self,
        snapshot: &DocumentSnapshot,
        stamp: AnalysisStamp,
        cancellation: &CancellationToken,
    ) -> Result<LanguageResult, LanguageError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::workspace_uri::WorkspaceUri;

    #[derive(Debug)]
    struct EmptyProvider;

    impl LanguageProvider for EmptyProvider {
        /// Returns a stamped empty result after checking cancellation and snapshot identity.
        fn analyze(
            &self,
            snapshot: &DocumentSnapshot,
            stamp: AnalysisStamp,
            cancellation: &CancellationToken,
        ) -> Result<LanguageResult, LanguageError> {
            cancellation.check()?;
            if stamp != AnalysisStamp::for_snapshot(snapshot, stamp.provider_generation) {
                return Err(LanguageError::StampMismatch);
            }
            Ok(LanguageResult {
                stamp,
                symbols: Vec::new(),
            })
        }
    }

    /// Confirms provider results retain the complete analysis stamp and cancellation behavior.
    #[test]
    fn language_provider_checks_stamp_and_cancellation() {
        let uri = match WorkspaceUri::parse("file:///repo/a.rs") {
            Ok(uri) => uri,
            Err(error) => panic!("unexpected URI error: {error:?}"),
        };
        let snapshot = DocumentSnapshot::new(DocumentId::new(2), 3, 4, uri, "fn main() {}");
        let stamp = AnalysisStamp::for_snapshot(&snapshot, 8);
        let token = CancellationToken::default();
        assert!(
            matches!(EmptyProvider.analyze(&snapshot, stamp, &token), Ok(result) if result.stamp == stamp)
        );
        token.cancel();
        assert_eq!(
            EmptyProvider.analyze(&snapshot, stamp, &token),
            Err(LanguageError::Cancelled)
        );
    }
}
