// @author kongweiguang
#![deny(unsafe_code)]

//! Save snapshot types, durable completion metadata, and publication coordination.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::buffer::{DocumentMetadata, InflightPins, SaveOutcome, SavePhase, TextBuffer};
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
mod retry;
mod streaming_decode;

pub use self::retry::{
    SAVE_RETRY_BACKOFF_MS, SaveFailureKind, classify_save_io_error, retry_transient_save,
};
pub(crate) use self::retry::retry_transient_with_thread_sleep;

pub(crate) use self::codec::{
    EncodedFile, file_hash, file_hash_open, table_from_handle, table_from_saved_file,
};
pub(crate) use self::owned_temp::{
    OwnedPublication, OwnedTempFile, PublishMode, is_recovery_required, is_target_mismatch,
    target_identity,
};
pub(crate) use self::reconcile::{reconcile_save, retry_remap};
pub(crate) use self::streaming_decode::source_bom_len;

/// A shared, idempotently released pin on one in-flight history savepoint.
#[derive(Debug)]
pub(crate) struct InflightPin {
    pins: Weak<Mutex<std::collections::BTreeMap<HistoryStateId, usize>>>,
    state: HistoryStateId,
    released: AtomicBool,
}

impl InflightPin {
    /// Registers one reference before a save session becomes visible to callers.
    fn new(pins: &InflightPins, state: HistoryStateId) -> Result<Arc<Self>, BufferError> {
        let mut guard = pins.lock().map_err(|_| BufferError::IoFailure)?;
        let next = guard
            .get(&state)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(BufferError::RevisionExhausted)?;
        guard.insert(state, next);
        drop(guard);
        Ok(Arc::new(Self {
            pins: Arc::downgrade(pins),
            state,
            released: AtomicBool::new(false),
        }))
    }

    /// Releases this save's reference without disturbing other sessions on the same state.
    pub(crate) fn release(&self) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(pins) = self.pins.upgrade() else {
            return;
        };
        let Ok(mut guard) = pins.lock() else {
            return;
        };
        let remove = match guard.get_mut(&self.state) {
            Some(count) => {
                *count = count.saturating_sub(1);
                *count == 0
            }
            None => false,
        };
        if remove {
            guard.remove(&self.state);
        }
    }
}

impl Drop for InflightPin {
    fn drop(&mut self) {
        self.release();
    }
}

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
    save_active: Arc<AtomicBool>,
    handed_off: bool,
    id: DocumentId,
    target: PathBuf,
    revision: DocumentRevision,
    history_state_id: HistoryStateId,
    source_generation: SourceGeneration,
    next_source_generation: SourceGeneration,
    source_fingerprint: Option<FileFingerprint>,
    table: PieceTable,
    metadata: DocumentMetadata,
    convert_line_ending: bool,
    phase: SavePhase,
    recovery: Option<Arc<RecoveryStream>>,
    worker: Option<Arc<RecoveryWorker>>,
    inflight_pin: Option<Arc<InflightPin>>,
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
    metadata: DocumentMetadata,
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
    inflight_pin: Option<Arc<InflightPin>>,
    recovery_id: RecoveryId,
    operation: SaveOperationId,
    old_generation: WalGeneration,
    save_intent: Option<SaveIntent>,
    rotation: Option<Rotation>,
    preserve_old: bool,
}

impl SaveCompletion {
    /// Releases the session's history pin after reconciliation has pinned the saved state.
    pub(crate) fn release_inflight(&self) {
        if let Some(pin) = self.inflight_pin.as_ref() {
            pin.release();
        }
    }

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
            metadata: session.metadata.clone(),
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
            inflight_pin: session.inflight_pin.clone(),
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
pub(crate) fn prepare_save(buffer: &mut TextBuffer) -> Result<SaveSession, BufferError> {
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
    let inflight_pin = Some(InflightPin::new(
        &buffer.inflight_pins,
        buffer.current_state,
    )?);
    buffer.save_active.store(true, Ordering::Release);
    Ok(SaveSession {
        save_active: Arc::clone(&buffer.save_active),
        handed_off: false,
        id: buffer.id,
        target,
        revision: buffer.revision,
        history_state_id: buffer.current_state,
        source_generation: buffer.source_generation,
        next_source_generation,
        source_fingerprint: buffer.external_fingerprint,
        table: buffer.table.clone(),
        metadata: buffer.metadata.clone(),
        convert_line_ending: buffer.metadata.line_ending != buffer.saved_metadata.line_ending,
        phase: SavePhase::Preparing,
        recovery,
        worker,
        inflight_pin,
        recovery_id,
        operation,
        old_generation,
    })
}

/// Validates that the target still matches its captured identity immediately before publication.
impl Drop for SaveSession {
    fn drop(&mut self) {
        if !self.handed_off {
            self.save_active.store(false, Ordering::Release);
        }
    }
}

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
