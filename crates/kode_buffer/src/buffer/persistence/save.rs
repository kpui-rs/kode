// @author kongweiguang

//! Save snapshot publication and revision-aware reconciliation.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::buffer::{DocumentMetadata, SaveOutcome, SavePhase, TextBuffer};
use crate::{BufferError, DocumentId, DocumentRevision, SourceGeneration};

mod codec;
mod reconcile;
use self::codec::{EncodedFile, file_hash, table_from_saved_file, write_and_flush};
pub(crate) use self::reconcile::reconcile_save;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

/// Fault point used by deterministic atomic-save tests and storage wrappers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFaultPoint {
    /// Fail after creating the sibling temporary file and before writing content.
    BeforeWrite,
    /// Fail after flushing the temporary file and before replacement.
    BeforeReplace,
    /// Simulate failure after replacement but before syncing its parent directory.
    AfterReplaceBeforeDirSync,
    /// Report a durable save while simulating immediate remap contention.
    AfterReplaceBeforeRemap,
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
    source_generation: SourceGeneration,
    next_source_generation: SourceGeneration,
    source_fingerprint: Option<FileFingerprint>,
    table: PieceTable,
    metadata: DocumentMetadata,
    phase: SavePhase,
}

impl SaveSession {
    /// Returns the revision pinned by this save snapshot.
    #[must_use]
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Returns the latest state-machine phase reached by this session.
    #[must_use]
    pub const fn phase(&self) -> SavePhase {
        self.phase
    }

    /// Writes, validates, and atomically publishes the pinned snapshot.
    pub fn publish(mut self, hooks: &dyn SaveHooks) -> SaveCompletion {
        let temporary = temporary_path(&self.target, self.id);
        self.phase = SavePhase::Writing;
        let encoded = match write_and_flush(&self, hooks, &temporary) {
            Ok(encoded) => encoded,
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                return SaveCompletion::aborted(&self, SavePhase::Writing, error);
            }
        };
        if hooks.fail_at(SaveFaultPoint::BeforeReplace) {
            let _ = fs::remove_file(&temporary);
            return SaveCompletion::aborted(&self, SavePhase::Publishing, BufferError::IoFailure);
        }
        self.phase = SavePhase::Validating;
        if let Err(error) = validate_target(&self) {
            let _ = fs::remove_file(&temporary);
            return SaveCompletion::aborted(&self, SavePhase::Conflict, error);
        }
        self.phase = SavePhase::Publishing;
        match publish_target(&self, &temporary, encoded) {
            PublicationState::Committed => committed_completion(&self, hooks),
            PublicationState::Conflict => {
                let _ = fs::remove_file(&temporary);
                SaveCompletion::aborted(&self, SavePhase::Conflict, BufferError::ExternalConflict)
            }
            PublicationState::Aborted => {
                let _ = fs::remove_file(&temporary);
                SaveCompletion::aborted(&self, SavePhase::Aborted, BufferError::IoFailure)
            }
            PublicationState::Indeterminate => {
                let _ = fs::remove_file(&temporary);
                recovery_required_completion(&self)
            }
        }
    }
}

/// Publishes a validated temporary file and resolves ambiguous replacement errors.
fn publish_target(
    session: &SaveSession,
    temporary: &Path,
    encoded: EncodedFile,
) -> PublicationState {
    let publication = if session.source_fingerprint.is_some() {
        crate::buffer::mmap_win32::replace_file(&session.target, temporary)
    } else {
        crate::buffer::mmap_win32::move_new_file(&session.target, temporary)
    };
    if publication.is_ok() {
        return PublicationState::Committed;
    }
    if session.source_fingerprint.is_none() {
        return if session.target.exists() {
            PublicationState::Conflict
        } else {
            PublicationState::Aborted
        };
    }
    reconcile_failed_publication(session, encoded)
}

/// Converts a confirmed replacement into a committed completion or a remap-pending result.
fn committed_completion(session: &SaveSession, hooks: &dyn SaveHooks) -> SaveCompletion {
    let directory_synced = !hooks.fail_at(SaveFaultPoint::AfterReplaceBeforeDirSync)
        && crate::buffer::mmap_win32::sync_parent_dir(&session.target).is_ok();
    if !directory_synced {
        let fingerprint = crate::buffer::mmap_win32::fingerprint(&session.target).ok();
        return match fingerprint {
            Some(fingerprint) => durability_uncertain_completion(session, fingerprint),
            None => recovery_required_completion(session),
        };
    }
    let fingerprint = crate::buffer::mmap_win32::fingerprint(&session.target).ok();
    if fingerprint.is_none() {
        return recovery_required_completion(session);
    }
    let phase = if hooks.fail_at(SaveFaultPoint::AfterReplaceBeforeRemap) {
        SavePhase::RemapPending
    } else {
        SavePhase::Committed
    };
    let outcome = if phase == SavePhase::RemapPending {
        SaveOutcome::CommittedRemapPending {
            revision: session.revision,
            path: session.target.clone(),
        }
    } else {
        SaveOutcome::Committed {
            revision: session.revision,
        }
    };
    SaveCompletion {
        id: session.id,
        target: session.target.clone(),
        revision: session.revision,
        source_generation: session.source_generation,
        next_source_generation: session.next_source_generation,
        fingerprint,
        outcome,
        phase,
    }
}

/// Preserves the committed revision while leaving its recovery journal for a later directory sync.
fn durability_uncertain_completion(
    session: &SaveSession,
    fingerprint: FileFingerprint,
) -> SaveCompletion {
    SaveCompletion {
        id: session.id,
        target: session.target.clone(),
        revision: session.revision,
        source_generation: session.source_generation,
        next_source_generation: session.next_source_generation,
        fingerprint: Some(fingerprint),
        outcome: SaveOutcome::CommittedDurabilityUncertain {
            saved_revision: session.revision,
            current_revision: session.revision,
            dirty: false,
        },
        phase: SavePhase::RemapPending,
    }
}

/// Marks an ambiguous replacement as recovery-required so a committed file is never called rolled back.
fn recovery_required_completion(session: &SaveSession) -> SaveCompletion {
    SaveCompletion {
        id: session.id,
        target: session.target.clone(),
        revision: session.revision,
        source_generation: session.source_generation,
        next_source_generation: session.next_source_generation,
        fingerprint: None,
        outcome: SaveOutcome::RecoveryRequired {
            revision: session.revision,
            path: session.target.clone(),
        },
        phase: SavePhase::RecoveryRequired,
    }
}

/// Durable result returned from the worker for owner-thread reconciliation.
#[derive(Clone, Debug)]
pub struct SaveCompletion {
    id: DocumentId,
    target: PathBuf,
    revision: DocumentRevision,
    source_generation: SourceGeneration,
    next_source_generation: SourceGeneration,
    fingerprint: Option<FileFingerprint>,
    outcome: SaveOutcome,
    phase: SavePhase,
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

    /// Builds a pre-commit result without changing the target file.
    fn aborted(session: &SaveSession, phase: SavePhase, error: BufferError) -> Self {
        Self {
            id: session.id,
            target: session.target.clone(),
            revision: session.revision,
            source_generation: session.source_generation,
            next_source_generation: session.next_source_generation,
            fingerprint: None,
            outcome: SaveOutcome::Aborted { phase, error },
            phase,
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
    Ok(SaveSession {
        id: buffer.id,
        target,
        revision: buffer.revision,
        source_generation: buffer.source_generation,
        next_source_generation,
        source_fingerprint: buffer.external_fingerprint,
        table: buffer.table.clone(),
        metadata: buffer.metadata.clone(),
        phase: SavePhase::Preparing,
    })
}

/// Retries a post-commit remap and recovery cleanup after the durable replacement point.
pub(crate) fn retry_remap(buffer: &mut TextBuffer) -> Result<(), BufferError> {
    if !buffer.remap_pending {
        return Ok(());
    }
    let target = buffer.metadata.path.clone().ok_or(BufferError::IoFailure)?;
    crate::buffer::mmap_win32::sync_parent_dir(&target).map_err(|_| BufferError::IoFailure)?;
    if buffer.revision != buffer.saved_revision {
        let text = buffer
            .table
            .read_text()
            .map_err(|_| BufferError::IoFailure)?;
        super::journal::rewrite_checkpoint_for_save(
            &target,
            buffer.id,
            buffer.external_fingerprint,
            buffer.revision,
            &text,
        )
        .map_err(|_| BufferError::IoFailure)?;
        buffer.queued_revision = buffer.revision;
        buffer.durable_revision = buffer.revision;
        buffer.remap_pending = false;
        buffer.dirty = true;
        buffer.save_phase = SavePhase::Idle;
        return Ok(());
    }
    let (table, fingerprint) = table_from_saved_file(
        &target,
        buffer.metadata.encoding,
        buffer.metadata.has_bom,
        buffer.metadata.strategy,
    )
    .map_err(|_| BufferError::IoFailure)?;
    super::journal::clear_wal(&target, buffer.id).map_err(|_| BufferError::IoFailure)?;
    buffer.table = table;
    buffer.external_fingerprint = Some(fingerprint);
    buffer.metadata.source_policy =
        if buffer.metadata.strategy == crate::BufferStrategy::PagedReadOnlyMmap {
            crate::SourceConsistencyPolicy::StableHandle
        } else {
            crate::SourceConsistencyPolicy::OwnedMemory
        };
    buffer.remap_pending = false;
    buffer.dirty = false;
    buffer.queued_revision = buffer.revision;
    buffer.durable_revision = buffer.revision;
    buffer.save_phase = SavePhase::Idle;
    Ok(())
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

/// Distinguishes a committed replacement from an intact old file after an ambiguous OS error.
fn reconcile_failed_publication(session: &SaveSession, expected: EncodedFile) -> PublicationState {
    if file_hash(&session.target)
        .is_some_and(|actual| actual.hash == expected.hash && actual.length == expected.length)
    {
        return PublicationState::Committed;
    }
    if session.source_fingerprint.is_some_and(|source| {
        crate::buffer::mmap_win32::fingerprint(&session.target).ok() == Some(source)
    }) {
        PublicationState::Aborted
    } else {
        PublicationState::Indeterminate
    }
}

/// Returns a sibling path that is unique and always opened with create-new semantics.
fn temporary_path(target: &Path, id: DocumentId) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    target.with_file_name(format!(".{name}.kode-{}-{serial}.tmp", id.raw()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PublicationState {
    Committed,
    Conflict,
    Aborted,
    Indeterminate,
}
