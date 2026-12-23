// @author kongweiguang
#![deny(unsafe_code)]

//! Revision-checked grouped edits with request idempotency and undo ownership.

use std::collections::BTreeMap;

use super::document::{DocumentSnapshot, Utf8Slice};
use super::identity::{DocumentId, RequestId};

/// One replacement against checked UTF-8 byte boundaries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    /// Half-open source range in the transaction's base snapshot.
    pub range: Utf8Slice,
    /// Replacement text inserted for this range.
    pub replacement: String,
}

/// A grouped edit tied to one document revision and one undo owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditTransaction {
    document_id: DocumentId,
    expected_revision: u64,
    source_generation: u64,
    request_id: RequestId,
    undo_owner: String,
    edits: Vec<TextEdit>,
}

impl EditTransaction {
    /// Creates a transaction; all edits are validated together when applied.
    #[must_use]
    pub fn new(
        document_id: DocumentId,
        expected_revision: u64,
        source_generation: u64,
        request_id: RequestId,
        undo_owner: impl Into<String>,
        edits: Vec<TextEdit>,
    ) -> Self {
        Self {
            document_id,
            expected_revision,
            source_generation,
            request_id,
            undo_owner: undo_owner.into(),
            edits,
        }
    }

    /// Returns the idempotency key of this request.
    #[must_use]
    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    /// Returns the undo ownership label applied to the grouped edits.
    #[must_use]
    pub fn undo_owner(&self) -> &str {
        &self.undo_owner
    }

    /// Applies all edits atomically or records no request and returns an error.
    pub fn apply(
        &self,
        current: &DocumentSnapshot,
        ledger: &mut EditRequestLedger,
    ) -> Result<EditOutcome, EditError> {
        if let Some(receipt) = ledger.applied.get(&self.request_id) {
            return if receipt.transaction == *self {
                Ok(EditOutcome::AlreadyApplied {
                    resulting_revision: receipt.resulting_revision,
                })
            } else {
                Err(EditError::RequestIdCollision)
            };
        }
        if current.document_id() != self.document_id {
            return Err(EditError::WrongDocument);
        }
        if current.revision() != self.expected_revision {
            return Err(EditError::StaleRevision);
        }
        if current.source_generation() != self.source_generation {
            return Err(EditError::StaleSourceGeneration);
        }
        validate_edits(current, &self.edits)?;
        let next_revision = current
            .revision()
            .checked_add(1)
            .ok_or(EditError::RevisionExhausted)?;
        let mut text = current.text().to_owned();
        let mut ordered: Vec<&TextEdit> = self.edits.iter().collect();
        ordered.sort_by_key(|edit| std::cmp::Reverse(edit.range.start()));
        for edit in ordered {
            text.replace_range(edit.range.range(), &edit.replacement);
        }
        let updated = DocumentSnapshot::new(
            current.document_id(),
            next_revision,
            current.source_generation(),
            current.uri().clone(),
            text,
        );
        ledger.applied.insert(
            self.request_id,
            AppliedEdit {
                transaction: self.clone(),
                resulting_revision: next_revision,
            },
        );
        Ok(EditOutcome::Applied(updated))
    }
}

/// Successful first application or an idempotent replay of a prior request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOutcome {
    /// The grouped transaction produced a new immutable snapshot.
    Applied(DocumentSnapshot),
    /// The request id and transaction matched an already committed edit.
    AlreadyApplied {
        /// Revision created by the original request.
        resulting_revision: u64,
    },
}

/// Failure to validate or commit a grouped edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The transaction targets another document identity.
    WrongDocument,
    /// The expected document revision no longer matches.
    StaleRevision,
    /// The backing source was replaced after the transaction was prepared.
    StaleSourceGeneration,
    /// A range is out of bounds or splits a UTF-8 scalar.
    InvalidRange,
    /// Two edits overlap or insert at the same byte position.
    OverlappingEdits,
    /// The request id was reused for a different transaction.
    RequestIdCollision,
    /// The document revision counter cannot advance.
    RevisionExhausted,
}

#[derive(Clone, Debug)]
struct AppliedEdit {
    transaction: EditTransaction,
    resulting_revision: u64,
}

/// Request ledger that makes successful transaction identifiers idempotent.
#[derive(Clone, Debug, Default)]
pub struct EditRequestLedger {
    applied: BTreeMap<RequestId, AppliedEdit>,
}

impl EditRequestLedger {
    /// Returns the count of distinct requests already committed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.applied.len()
    }

    /// Returns whether no edit request has been committed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.applied.is_empty()
    }
}

/// Checks range boundaries and rejects overlapping edits before any text mutation.
fn validate_edits(snapshot: &DocumentSnapshot, edits: &[TextEdit]) -> Result<(), EditError> {
    let mut ordered: Vec<&TextEdit> = edits.iter().collect();
    ordered.sort_by_key(|edit| (edit.range.start(), edit.range.end()));
    for edit in &ordered {
        if snapshot
            .slice(edit.range.start(), edit.range.end())
            .is_err()
        {
            return Err(EditError::InvalidRange);
        }
    }
    for pair in ordered.windows(2) {
        if pair[0].range.end() > pair[1].range.start()
            || pair[0].range.start() == pair[1].range.start()
        {
            return Err(EditError::OverlappingEdits);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::workspace_uri::WorkspaceUri;

    /// Builds a stable fixture snapshot for transaction tests.
    fn snapshot(revision: u64) -> DocumentSnapshot {
        let uri = match WorkspaceUri::parse("file:///repo/file.txt") {
            Ok(uri) => uri,
            Err(error) => panic!("unexpected URI error: {error:?}"),
        };
        DocumentSnapshot::new(DocumentId::new(1), revision, 5, uri, "alpha beta")
    }

    /// Confirms grouped application, exact replay idempotency, and stale revision rejection.
    #[test]
    fn edits_are_atomic_idempotent_and_revision_checked() {
        let base = snapshot(8);
        let first_range = match base.slice(0, 5) {
            Ok(range) => range,
            Err(error) => panic!("unexpected slice error: {error:?}"),
        };
        let second_range = match base.slice(6, 10) {
            Ok(range) => range,
            Err(error) => panic!("unexpected slice error: {error:?}"),
        };
        let transaction = EditTransaction::new(
            base.document_id(),
            8,
            5,
            RequestId::new(44),
            "extension:format",
            vec![
                TextEdit {
                    range: first_range,
                    replacement: "ALPHA".to_owned(),
                },
                TextEdit {
                    range: second_range,
                    replacement: "BETA".to_owned(),
                },
            ],
        );
        let mut ledger = EditRequestLedger::default();
        let outcome = transaction.apply(&base, &mut ledger);
        assert!(
            matches!(outcome, Ok(EditOutcome::Applied(ref value)) if value.text() == "ALPHA BETA")
        );
        assert_eq!(
            transaction.apply(&base, &mut ledger),
            Ok(EditOutcome::AlreadyApplied {
                resulting_revision: 9
            })
        );
        let stale = EditTransaction::new(
            base.document_id(),
            7,
            5,
            RequestId::new(45),
            "user",
            Vec::new(),
        );
        assert_eq!(
            stale.apply(&base, &mut ledger),
            Err(EditError::StaleRevision)
        );
        assert_eq!(ledger.len(), 1);
    }
}
