// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded per-document diagnostic publication with revision stamps.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use super::document::Utf8Slice;
use super::identity::DocumentId;

/// A host-renderable diagnostic that contains no mutable document reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Checked source range within the stamped document snapshot.
    pub range: Utf8Slice,
    /// Provider-local stable diagnostic code.
    pub code: u32,
    /// Short display message supplied by the provider.
    pub message: String,
    /// Severity rank, where zero is the strongest level.
    pub severity: u8,
}

/// Identity tuple for a published diagnostic set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiagnosticStamp {
    /// Target document identity.
    pub document_id: DocumentId,
    /// Target document revision.
    pub revision: u64,
    /// Provider generation.
    pub generation: u64,
}

/// One complete, bounded diagnostic set for a document revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticSet {
    stamp: DiagnosticStamp,
    diagnostics: Vec<Diagnostic>,
}

impl DiagnosticSet {
    /// Returns the document, revision, and generation stamp.
    #[must_use]
    pub const fn stamp(&self) -> DiagnosticStamp {
        self.stamp
    }

    /// Returns the bounded diagnostic records.
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

/// Diagnostic publication failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticError {
    /// The set exceeds the configured per-document limit.
    LimitExceeded,
}

/// Stores the most recently published set for each document with a hard count limit.
#[derive(Debug)]
pub struct DiagnosticPublisher {
    limit: usize,
    sets: Mutex<BTreeMap<DocumentId, DiagnosticSet>>,
}

impl Default for DiagnosticPublisher {
    /// Creates a publisher with the frozen default limit of 5,000 diagnostics per document.
    fn default() -> Self {
        Self::new(5_000)
    }
}

impl DiagnosticPublisher {
    /// Creates a publisher with a host-selected hard per-document limit.
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            sets: Mutex::new(BTreeMap::new()),
        }
    }

    /// Replaces one complete document set after checking its count bound.
    pub fn publish(
        &self,
        stamp: DiagnosticStamp,
        diagnostics: Vec<Diagnostic>,
    ) -> Result<(), DiagnosticError> {
        if diagnostics.len() > self.limit {
            return Err(DiagnosticError::LimitExceeded);
        }
        lock(&self.sets).insert(stamp.document_id, DiagnosticSet { stamp, diagnostics });
        Ok(())
    }

    /// Returns the most recently published set for one document.
    #[must_use]
    pub fn get(&self, document_id: DocumentId) -> Option<DiagnosticSet> {
        lock(&self.sets).get(&document_id).cloned()
    }

    /// Removes and returns the published set for one closed document.
    pub fn remove(&self, document_id: DocumentId) -> Option<DiagnosticSet> {
        lock(&self.sets).remove(&document_id)
    }
}

/// Recovers a poisoned mutex while retaining the last complete set.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms sets replace atomically and preserve the exact document revision stamp.
    #[test]
    fn publisher_bounds_and_stamps_document_sets() {
        let publisher = DiagnosticPublisher::new(1);
        let stamp = DiagnosticStamp {
            document_id: DocumentId::new(9),
            revision: 12,
            generation: 3,
        };
        let diagnostic = Diagnostic {
            range: Utf8Slice::new("abc", 0, 1).unwrap_or_else(|error| panic!("{error:?}")),
            code: 7,
            message: "issue".to_owned(),
            severity: 2,
        };
        assert!(publisher.publish(stamp, vec![diagnostic.clone()]).is_ok());
        assert_eq!(
            publisher.get(stamp.document_id).map(|set| set.stamp()),
            Some(stamp)
        );
        assert_eq!(
            publisher.publish(stamp, vec![diagnostic.clone(), diagnostic]),
            Err(DiagnosticError::LimitExceeded)
        );
    }
}
