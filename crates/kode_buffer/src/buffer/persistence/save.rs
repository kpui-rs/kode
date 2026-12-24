// @author kongweiguang
#![deny(unsafe_code)]

//! Save snapshot types, durable completion metadata, and publication coordination.

use std::path::PathBuf;
use std::sync::Arc;

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::buffer::{DocumentMetadata, SaveOutcome, SavePhase, TextBuffer};
use crate::{BufferError, DocumentId, DocumentRevision, HistoryStateId, SourceGeneration};

use super::manifest::{SaveIntent, SaveOperationId, WalGeneration};
use super::recovery_id::RecoveryId;
use super::stream::{RecoveryStream, Rotation};
use super::worker::RecoveryWorker;

mod codec;
mod owned_temp;
#[cfg(test)]
mod owned_temp_tests;
mod publish;
mod reconcile;

pub(crate) use self::codec::{EncodedFile, file_hash, table_from_saved_file};
pub(crate) use self::owned_temp::OwnedTempFile;
pub(crate) use self::reconcile::{reconcile_save, retry_remap};

/// Fault point used by deterministic atomic-save and rotation tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveFaultPoint {
    /// Fail after creating the sibling temporary file and before writing content.
    BeforeWrite,
    /// Fail after flushing the temporary file and before replacement.
    BeforeReplace,
    /// Fail before writing the durable save intent.
    BeforeSaveIntent,
    /// Fail after the save intent and before file replacement.
    AfterSaveIntentBeforeReplace,
    /// Simulate failure after replacement but before syncing its parent directory.
    AfterReplaceBeforeDirSync,
    /// Report a durable save while simulating immediate remap contention.
    AfterReplaceBeforeRemap,
    /// Stop after file revalidation and before manifest rotation.
    BeforeManifestRotation,
    /// Stop after manifest rotation and before old-generation cleanup.
    AfterManifestRotationBeforeCleanup,
    /// Stop before retiring a generation after rotation.
    BeforeJournalDelete,
}

/// Save fault-injection seam.
pub trait SaveHooks: std::fmt::Debug + Send + Sync {
    /// Returns `true` when the requested save point should fail.
    fn fail_at(&self, point: SaveFaultPoint) -> bool;
}

/// Deterministic hook that fails at one selected save point.
#[derive(Clone, Copy, Debug, Default)]
pub struct SaveFaults {
    point: Option<SaveFaultPoint>,
}

impl SaveFaults {
    /// Creates a hook that fails at `point`.
    #[must_use]
    pub const fn at(point: SaveFaultPoint) -> Self {
        Self { point: Some(point) }
    }
}

impl SaveHooks for SaveFaults {
    fn fail_at(&self, point: SaveFaultPoint) -> bool {
        self.point == Some(point)
    }
}

/// Immutable document snapshot that can be written on a worker and reconciled later.
#[derive(Debug)]
pub struct SaveSession {
    id: DocumentId,
    target: PathBuf,
    revision: DocumentRevision,
    history_state_id: HistoryStateId,
    source_generation: SourceGeneration,
    next_source_generation: SourceGeneration,
    source_fingerprint: Option<FileFingerprint>,
    table: PieceTable,
    metadata: DocumentMetadata,
    phase: SavePhase,
    recovery: Option<Arc<RecoveryStream>>,
    worker: Option<Arc<RecoveryWorker>>,
    recovery_id: RecoveryId,
    operation: SaveOperationId,
    old_generation: WalGeneration,
}

impl SaveSession {
    /// Returns the revision pinned by this save snapshot.
    #[must_use]
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Returns the exact history savepoint pinned by this save snapshot.
    #[must_use]
    pub const fn history_state_id(&self) -> HistoryStateId {
        self.history_state_id
    }

    /// Returns the latest state-machine phase reached by this session.
    #[must_use]
    pub const fn phase(&self) -> SavePhase {
        self.phase
    }

    /// Returns the recovery stream identity assigned to this save.
    #[must_use]
    pub const fn recovery_id(&self) -> RecoveryId {
        self.recovery_id
    }

    /// Returns the save operation identity.
    #[must_use]
    pub const fn save_operation_id(&self) -> SaveOperationId {
        self.operation
    }
}

/// Durable result returned from the worker for owner-thread reconciliation.
#[derive(Clone, Debug)]
pub struct SaveCompletion {
    id: DocumentId,
    target: PathBuf,
    revision: DocumentRevision,
    saved_history_state: HistoryStateId,
    source_generation: SourceGeneration,
    next_source_generation: SourceGeneration,
    fingerprint: Option<FileFingerprint>,
    published_digest: Option<EncodedFile>,
    outcome: SaveOutcome,
    phase: SavePhase,
    recovery: Option<Arc<RecoveryStream>>,
    worker: Option<Arc<RecoveryWorker>>,
    recovery_id: RecoveryId,
    operation: SaveOperationId,
    old_generation: WalGeneration,
    save_intent: Option<SaveIntent>,
    rotation: Option<Rotation>,
    preserve_old: bool,
}

impl SaveCompletion {
    /// Returns the publication result before the live buffer adopts the new baseline.
    #[must_use]
    pub const fn outcome(&self) -> &SaveOutcome {
        &self.outcome
    }

    /// Returns the terminal phase reached by the worker publication.
    #[must_use]
    pub const fn phase(&self) -> SavePhase {
        self.phase
    }

    /// Returns the history savepoint that reconciliation must pin directly.
    #[must_use]
    pub const fn saved_history_state(&self) -> HistoryStateId {
        self.saved_history_state
    }

    /// Alias for `saved_history_state` using the session terminology.
    #[must_use]
    pub const fn history_state_id(&self) -> HistoryStateId {
        self.saved_history_state
    }

    /// Returns the recovery identity associated with this completion.
    #[must_use]
    pub const fn recovery_id(&self) -> RecoveryId {
        self.recovery_id
    }

    /// Returns the save operation identity associated with this completion.
    #[must_use]
    pub const fn save_operation_id(&self) -> SaveOperationId {
        self.operation
    }

    /// Returns the generation that was active when this save began.
    #[must_use]
    pub const fn old_generation(&self) -> WalGeneration {
        self.old_generation
    }

    /// Returns the durable intent captured before publication, when one was written.
    #[must_use]
    pub const fn save_intent(&self) -> Option<&SaveIntent> {
        self.save_intent.as_ref()
    }

    /// Builds a pre-commit result without changing the target file.
    fn aborted(session: &SaveSession, phase: SavePhase, error: BufferError) -> Self {
        Self {
            id: session.id,
            target: session.target.clone(),
            revision: session.revision,
            saved_history_state: session.history_state_id,
            source_generation: session.source_generation,
            next_source_generation: session.next_source_generation,
            fingerprint: None,
            published_digest: None,
            outcome: SaveOutcome::Aborted { phase, error },
            phase,
            recovery: session.recovery.clone(),
            worker: session.worker.clone(),
            recovery_id: session.recovery_id,
            operation: session.operation,
            old_generation: session.old_generation,
            save_intent: None,
            rotation: None,
            preserve_old: false,
        }
    }
}

/// Captures an immutable save snapshot while retaining the live buffer for concurrent edits.
pub(crate) fn prepare_save(buffer: &TextBuffer) -> Result<SaveSession, BufferError> {
    if buffer.metadata.source_policy == crate::SourceConsistencyPolicy::LiveReadOnly {
        return Err(BufferError::ReadOnlySource);
    }
    if buffer.metadata.binary_protected {
        return Err(BufferError::ContentProtected);
    }
    let target = buffer.metadata.path.clone().ok_or(BufferError::IoFailure)?;
    let next_source_generation = buffer
        .source_generation
        .next()
        .ok_or(BufferError::RevisionExhausted)?;
    let recovery = buffer.recovery_stream.clone();
    let worker = buffer.recovery_worker.clone();
    let (recovery_id, operation, old_generation) = match recovery.as_ref() {
        Some(stream) => (
            stream.recovery_id(),
            stream.next_operation().map_err(super::recovery_to_buffer)?,
            stream.manifest().active_generation(),
        ),
        None => (
            RecoveryId::from_bytes([0; 16]),
            SaveOperationId::new(1),
            WalGeneration::FIRST,
        ),
    };
    Ok(SaveSession {
        id: buffer.id,
        target,
        revision: buffer.revision,
        history_state_id: buffer.current_state,
        source_generation: buffer.source_generation,
        next_source_generation,
        source_fingerprint: buffer.external_fingerprint,
        table: buffer.table.clone(),
        metadata: buffer.metadata.clone(),
        phase: SavePhase::Preparing,
        recovery,
        worker,
        recovery_id,
        operation,
        old_generation,
    })
}

/// Validates that the target still matches its captured identity immediately before publication.
fn validate_target(session: &SaveSession) -> Result<(), BufferError> {
    match (
        session.source_fingerprint,
        crate::buffer::mmap_win32::fingerprint(&session.target),
    ) {
        (Some(expected), Ok(actual)) if expected == actual => Ok(()),
        (Some(_), Ok(_)) => Err(BufferError::ExternalConflict),
        (Some(_), Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(BufferError::ExternalConflict)
        }
        (Some(_), Err(_)) => Err(BufferError::IoFailure),
        (None, Ok(_)) => Err(BufferError::ExternalConflict),
        (None, Err(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        (None, Err(_)) => Err(BufferError::IoFailure),
    }
}
