// @author kongweiguang
#![deny(unsafe_code)]

//! Typed reconciliation of every durable save outcome at the workbench boundary.

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use kode_buffer::{BufferError, DocumentRevision, SaveOutcome, SavePhase};

use crate::services::identity::DocumentId;

use super::registry::ResourceId;

/// The typed abort classification exposed to status UI and close negotiation.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAbortReason {
    /// The source or operation identity changed.
    Conflict,
    /// Storage access was denied or unavailable.
    Permission,
    /// Content, encoding, or operation validation failed.
    Validation,
    /// The user or host cancelled the operation.
    Cancel,
    /// Recovery state requires explicit intervention.
    Recovery,
    /// A future buffer error has no established classification yet.
    Unknown,
}

/// A lossless workbench-level projection of one `SaveOutcome`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    /// Publication and reconciliation completed.
    Committed {
        /// Saved revision.
        revision: DocumentRevision,
    },
    /// Publication committed but remap or cleanup remains unresolved.
    CommittedRemapPending {
        /// Saved revision.
        revision: DocumentRevision,
        /// Publication target.
        path: PathBuf,
    },
    /// Replacement crossed the publication boundary with uncertain durability.
    CommittedDurabilityUncertain {
        /// Revision in the replaced file.
        saved_revision: DocumentRevision,
        /// Newest live revision after reconciliation.
        current_revision: DocumentRevision,
        /// Whether newer unsaved edits remain.
        dirty: bool,
    },
    /// Publication aborted before a committed outcome was established.
    Aborted {
        /// Last phase reached.
        phase: SavePhase,
        /// Typed reason for status presentation.
        reason: SaveAbortReason,
        /// Original buffer error retained for diagnostics.
        error: BufferError,
    },
    /// Publication or recovery state requires manual intervention.
    RecoveryRequired {
        /// Revision associated with the recovery request.
        revision: DocumentRevision,
        /// Recovery or publication path whose notices must be preserved.
        path: PathBuf,
    },
}

impl SaveStatus {
    /// Returns whether close negotiation must treat this outcome as unresolved.
    #[must_use]
    pub const fn is_pending_publication(&self) -> bool {
        matches!(
            self,
            Self::CommittedRemapPending { .. }
                | Self::CommittedDurabilityUncertain { .. }
                | Self::RecoveryRequired { .. }
        )
    }

    /// Returns a stable, redacted label suitable for semantic inspection.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Committed { .. } => "committed",
            Self::CommittedRemapPending { .. } => "remap-pending",
            Self::CommittedDurabilityUncertain { .. } => "durability-uncertain",
            Self::Aborted { .. } => "aborted",
            Self::RecoveryRequired { .. } => "recovery-required",
        }
    }

    /// Builds the user-visible notice without discarding unresolved durability information.
    fn notice(&self) -> String {
        match self {
            Self::Committed { revision } => {
                format!("Saved revision {}.", revision.raw())
            }
            Self::CommittedRemapPending { revision, path } => format!(
                "Saved revision {}; remap or recovery cleanup is pending for {}.",
                revision.raw(),
                path.display()
            ),
            Self::CommittedDurabilityUncertain {
                saved_revision,
                current_revision,
                dirty,
            } => format!(
                "Save durability is uncertain for revision {} (live revision {}, dirty: {}).",
                saved_revision.raw(),
                current_revision.raw(),
                dirty
            ),
            Self::Aborted {
                phase,
                reason,
                error,
            } => format!(
                "Save aborted in {phase:?} ({reason:?}): {error}. Dirty state was preserved."
            ),
            Self::RecoveryRequired { revision, path } => format!(
                "Recovery is required for revision {}; WAL and backup notices are preserved for {}.",
                revision.raw(),
                path.display()
            ),
        }
    }
}

/// One document's latest save status and its user-visible reconciliation notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveStatusRecord {
    document_id: DocumentId,
    resource_id: ResourceId,
    status: SaveStatus,
    notice: String,
}

impl SaveStatusRecord {
    /// Reconciles every outcome variant exhaustively into one typed record.
    #[must_use]
    pub fn new(document_id: DocumentId, resource_id: ResourceId, outcome: &SaveOutcome) -> Self {
        let status = match outcome {
            SaveOutcome::Committed { revision } => SaveStatus::Committed {
                revision: *revision,
            },
            SaveOutcome::CommittedRemapPending { revision, path } => {
                SaveStatus::CommittedRemapPending {
                    revision: *revision,
                    path: path.clone(),
                }
            }
            SaveOutcome::CommittedDurabilityUncertain {
                saved_revision,
                current_revision,
                dirty,
            } => SaveStatus::CommittedDurabilityUncertain {
                saved_revision: *saved_revision,
                current_revision: *current_revision,
                dirty: *dirty,
            },
            SaveOutcome::Aborted { phase, error } => SaveStatus::Aborted {
                phase: *phase,
                reason: abort_reason(*error),
                error: *error,
            },
            SaveOutcome::RecoveryRequired { revision, path } => SaveStatus::RecoveryRequired {
                revision: *revision,
                path: path.clone(),
            },
        };
        let notice = status.notice();
        Self {
            document_id,
            resource_id,
            status,
            notice,
        }
    }

    /// Returns the document whose save was reconciled.
    #[must_use]
    pub const fn document_id(&self) -> DocumentId {
        self.document_id
    }

    /// Returns the stable resource whose save was reconciled.
    #[must_use]
    pub const fn resource_id(&self) -> ResourceId {
        self.resource_id
    }

    /// Returns the typed outcome projection.
    #[must_use]
    pub const fn status(&self) -> &SaveStatus {
        &self.status
    }

    /// Returns the notice intended for status UI.
    #[must_use]
    pub fn notice(&self) -> &str {
        &self.notice
    }
}

/// Classifies buffer failures without erasing the original diagnostic.
fn abort_reason(error: BufferError) -> SaveAbortReason {
    match error {
        BufferError::ExternalConflict
        | BufferError::StaleRevision { .. }
        | BufferError::StaleHistory
        | BufferError::CompletionIdentityMismatch
        | BufferError::SaveInProgress => SaveAbortReason::Conflict,
        BufferError::IoFailure | BufferError::StreamLocked => SaveAbortReason::Permission,
        BufferError::Cancelled => SaveAbortReason::Cancel,
        BufferError::QueueFull
        | BufferError::CheckpointDegraded
        | BufferError::RecoveryConfirmationRequired
        | BufferError::ManualRecoveryRequired { .. }
        | BufferError::RecoveryRequired
        | BufferError::DurabilityUncertain => SaveAbortReason::Recovery,
        BufferError::SelectionOutOfBounds { .. }
        | BufferError::InvalidUtf8Boundary { .. }
        | BufferError::OffsetOverflow
        | BufferError::InvalidText
        | BufferError::UnmappableCharacter
        | BufferError::ContentProtected
        | BufferError::RevisionExhausted
        | BufferError::InvalidPattern
        | BufferError::IndexPending
        | BufferError::ReadOnlySource => SaveAbortReason::Validation,
        _ => SaveAbortReason::Unknown,
    }
}
