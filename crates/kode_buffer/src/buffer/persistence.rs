// @author kongweiguang
#![deny(unsafe_code)]

//! Encoding, delta recovery, and revision-aware durable save coordination.

mod encoding;
mod journal;
pub mod manifest;
#[cfg(test)]
#[path = "persistence/manifest_tests.rs"]
mod manifest_tests;
pub mod recovery_id;
#[cfg(test)]
#[path = "persistence/replay_tests.rs"]
mod replay_tests;
#[cfg(test)]
#[path = "persistence/durability_support.rs"]
mod durability_support;
#[cfg(test)]
#[path = "persistence/durability_tests.rs"]
mod durability_tests;
#[cfg(test)]
#[path = "persistence/commit_tests.rs"]
mod commit_tests;
#[cfg(test)]
#[path = "persistence/recovery_race_tests.rs"]
mod recovery_race_tests;
mod save;
#[cfg(test)]
#[path = "persistence/save_recovery_tests.rs"]
mod save_recovery_tests;
pub mod stream;
pub mod stream_lock;
#[cfg(test)]
#[path = "persistence/stream_tests.rs"]
mod stream_tests;
mod wal_recovery;
pub mod worker;

pub use manifest::{
    ContentDigest, DiscardIntent, RecoveryManifest, RecoveryPaths, RecoveryStatus, SaveIntent,
    SaveOperationId, WalGeneration, default_recovery_root, recovery_root_with, workspace_hash,
};
pub use recovery_id::{FillRandom, ParseRecoveryIdError, RecoveryId};
pub use save::{
    SAVE_RETRY_BACKOFF_MS, SaveCompletion, SaveFailureKind, SaveFaultPoint, SaveFaults, SaveHooks,
    SaveSession, classify_save_io_error, retry_transient_save,
};
pub use stream::cleanup::{CleanupReport, cleanup_stale_directory};
pub use stream::recovery::RecoveryReport;
pub use stream::{RecoveryCandidate, RecoveryError, RecoveryResult, RecoveryStream};
pub use stream_lock::StreamLock;
pub use wal_recovery::{
    WAL_DEBOUNCE_MS, WalDebounceGate, WalRecoverySummary, discard_recovery_dir,
    inspect_recovery_dir,
};
pub use worker::{
    MAX_RECOVERY_QUEUE_BYTES, RECOVERY_QUEUE_BUDGET_BYTES, RecoveryQueueError, RecoveryTask,
    RecoveryWorker, RecoveryWorkerStatus,
};

use crate::{BufferError, BufferIoResult, SaveOutcome};

pub(super) use self::encoding::{detect_document_with_encoding, detect_document_with_policy};
pub use self::journal::CheckpointPhase;
pub(super) use self::journal::journal_path;
pub(crate) use self::journal::validate_transaction_edits as validate_recovery_transaction;
pub(super) use self::save::{prepare_save, reconcile_save, retry_remap};
pub(crate) use self::save::{source_bom_len, table_from_handle};
pub(crate) use self::worker::{WalTask, recovery_transaction_bytes};

/// Maps a recovery coordination failure without discarding its typed category.
pub(crate) fn recovery_to_buffer(error: RecoveryError) -> BufferError {
    match error {
        RecoveryError::StreamLocked(_) => BufferError::StreamLocked,
        RecoveryError::LegacyV2ConfirmationRequired(_) => BufferError::RecoveryConfirmationRequired,
        RecoveryError::ManualRecoveryRequired {
            valid_prefix_end,
            corrupt_offset,
            ..
        } => BufferError::ManualRecoveryRequired {
            valid_prefix_end,
            corrupt_offset,
        },
        RecoveryError::Queue(error) => queue_to_buffer(&error),
        RecoveryError::BaselineMismatch => BufferError::ExternalConflict,
        RecoveryError::RecoveryRequired => BufferError::RecoveryRequired,
        RecoveryError::DurabilityUncertain | RecoveryError::ManifestDurabilityUncertain => {
            BufferError::DurabilityUncertain
        }
        RecoveryError::ManifestBackupCleanup(_) => BufferError::RecoveryRequired,
        RecoveryError::ManifestPrePublish(_) => BufferError::IoFailure,
        RecoveryError::CheckpointDegraded(_) => BufferError::CheckpointDegraded,
        RecoveryError::Io(error) if save::is_target_mismatch(&error) => {
            BufferError::ExternalConflict
        }
        RecoveryError::Io(error) if save::is_recovery_required(&error) => {
            BufferError::RecoveryRequired
        }
        RecoveryError::Io(_)
        | RecoveryError::IdentityMismatch
        | RecoveryError::InvalidState(_)
        | RecoveryError::Discarded => BufferError::IoFailure,
    }
}

/// Maps worker admission and durability failures to the buffer error channel.
pub(crate) fn queue_to_buffer(error: &RecoveryQueueError) -> BufferError {
    match error {
        RecoveryQueueError::QueueFull { .. } => BufferError::QueueFull,
        RecoveryQueueError::CheckpointDegraded => BufferError::CheckpointDegraded,
        RecoveryQueueError::Shutdown
        | RecoveryQueueError::Timeout
        | RecoveryQueueError::Poisoned
        | RecoveryQueueError::Spawn(_) => BufferError::IoFailure,
    }
}

impl crate::buffer::TextBuffer {
    /// Opens the lazy per-user stream and its worker before the first disk edit.
    pub(crate) fn ensure_recovery(&mut self) -> BufferIoResult<std::sync::Arc<RecoveryStream>> {
        let discarded = self
            .recovery_stream
            .as_ref()
            .filter(|stream| stream.is_discarded())
            .map(|stream| stream.manifest());
        if let Some(manifest) = discarded {
            if self.revision != manifest.saved_rev()
                || self.current_state != manifest.saved_history_state()
                || self.pending_completion.is_some()
            {
                return Err(BufferError::RecoveryRequired);
            }
            if let Some(worker) = self.recovery_worker.take() {
                let _ = worker.shutdown(std::time::Duration::from_secs(2));
            }
            self.recovery_stream = None;
            self.pending_streaming_retry = None;
            self.checkpoint_degraded = false;
            self.save_operation = None;
        } else if let Some(stream) = self.recovery_stream.as_ref() {
            return Ok(std::sync::Arc::clone(stream));
        }
        let path = self.metadata.path.clone().ok_or(BufferError::IoFailure)?;
        let stream = std::sync::Arc::new(
            RecoveryStream::open_fresh_with_savepoint(
                &path,
                self.id,
                self.revision,
                self.current_state,
                self.external_fingerprint,
            )
            .map_err(recovery_to_buffer)?,
        );
        let worker = std::sync::Arc::new(RecoveryWorker::new());
        self.recovery_stream = Some(std::sync::Arc::clone(&stream));
        self.recovery_worker = Some(worker);
        Ok(stream)
    }

    /// Flushes accepted recovery work without changing the live document revision.
    pub fn flush_recovery(&self) -> BufferIoResult<()> {
        if self.pending_streaming_retry.is_some() {
            return Err(BufferError::CheckpointDegraded);
        }
        match self.recovery_worker.as_ref() {
            Some(worker) => worker.flush().map_err(|error| queue_to_buffer(&error)),
            None => Ok(()),
        }
    }

    /// Returns the current structured recovery status when a stream is active.
    pub fn inspect_recovery(&self) -> BufferIoResult<Option<RecoveryStatus>> {
        match self.recovery_stream.as_ref() {
            Some(stream) => {
                self.flush_recovery()?;
                stream.inspect().map(Some).map_err(recovery_to_buffer)
            }
            None => Ok(None),
        }
    }

    /// Saves the document using an immutable save snapshot and durable publication boundary.
    pub fn save(&mut self) -> BufferIoResult<SaveOutcome> {
        self.save_with_hooks(&SaveFaults::default())
    }

    /// Saves with a deterministic storage hook for fault-injection tests.
    pub fn save_with_hooks(&mut self, hooks: &dyn SaveHooks) -> BufferIoResult<SaveOutcome> {
        let session = self.begin_save()?;
        let completion = session.publish(hooks);
        self.complete_save(completion)
    }

    /// Pins an immutable snapshot that may be published on a worker while this buffer keeps editing.
    pub fn begin_save(&mut self) -> BufferIoResult<SaveSession> {
        if self.save_active.load(std::sync::atomic::Ordering::Acquire) {
            return Err(BufferError::SaveInProgress);
        }
        if self.metadata.path.is_some() {
            self.ensure_recovery()?;
            self.flush_recovery()?;
        }
        let session = prepare_save(self)?;
        self.save_operation = Some(session.save_operation_id());
        self.save_phase = crate::SavePhase::Preparing;
        Ok(session)
    }

    /// Reconciles a worker's save result and preserves edits beyond its pinned revision.
    pub fn complete_save(&mut self, completion: SaveCompletion) -> BufferIoResult<SaveOutcome> {
        reconcile_save(self, completion)
    }

    /// Retries a post-commit remap and retains concurrent edits during recovery cleanup.
    pub fn retry_remap(&mut self) -> BufferIoResult<()> {
        retry_remap(self)
    }

    /// Applies the latest recovered logical delta's inverse as one new edit transaction.
    pub fn undo_recovered(&mut self) -> BufferIoResult<bool> {
        let Some(transaction) = self.recovered_undo.take() else {
            return Ok(false);
        };
        let state = self
            .recovered_undo_state
            .ok_or(BufferError::RecoveryRequired)?;
        match self.apply_history_transaction(&transaction, state) {
            Ok(_) => {
                self.recovered_undo_state = None;
                self.recovered_forward_edits.clear();
                self.recovered_undo_unavailable_reason = Some("recovered undo consumed");
                Ok(true)
            }
            Err(error) => {
                self.recovered_undo = Some(transaction);
                self.recovered_undo_state = Some(state);
                Err(error)
            }
        }
    }

    /// Retries retained WAL work after an explicit durability recovery action.
    pub fn retry_recovery(&mut self) -> BufferIoResult<()> {
        if let Some(task) = self.pending_streaming_retry.take() {
            match task.execute() {
                Ok(()) => {
                    let revision = task.revision();
                    if let Some(worker) = self.recovery_worker.as_ref() {
                        worker.seed_durable(revision);
                    }
                    if self.durable_revision.raw() < revision.raw() {
                        self.durable_revision = revision;
                    }
                    self.checkpoint_degraded = false;
                    if let Some(stream) = self.recovery_stream.as_ref() {
                        stream.clear_checkpoint_degraded();
                    }
                }
                Err(error) => {
                    self.pending_streaming_retry = Some(task);
                    return Err(recovery_to_buffer(error));
                }
            }
        }
        let worker = self
            .recovery_worker
            .as_ref()
            .ok_or(BufferError::IoFailure)?;
        worker.retry().map_err(|error| queue_to_buffer(&error))?;
        worker.flush().map_err(|error| queue_to_buffer(&error))?;
        self.checkpoint_degraded = false;
        if let Some(stream) = self.recovery_stream.as_ref() {
            stream.clear_checkpoint_degraded();
        }
        Ok(())
    }

    /// Adopts a completed out-of-band external write as the new clean baseline.
    ///
    /// E0-003: after the user chooses Keep Mine (Overwrite), Reload Disk, or Save As, the on-disk
    /// bytes changed behind the buffer's pinned fingerprint. Re-pinning that fingerprint here stops
    /// a later ordinary `save()` from wrongly reporting an external conflict, so `Ctrl+S` can never
    /// stay permanently deadlocked after a conflict is resolved.
    pub fn adopt_external_write_baseline(&mut self, path: &std::path::Path) -> BufferIoResult<()> {
        let fingerprint =
            crate::buffer::mmap_win32::fingerprint(path).map_err(|_| BufferError::IoFailure)?;
        self.external_fingerprint = Some(fingerprint);
        self.metadata.original_len = std::fs::metadata(path)
            .map(|meta| meta.len())
            .unwrap_or_else(|_| self.table.len());
        // The old recovery stream pinned the previous disk baseline. Retire it (tombstone) so the
        // next save opens a fresh stream against the just-adopted fingerprint instead of failing
        // publication with a stale-baseline IoFailure.
        if let Some(stream) = self.recovery_stream.take() {
            if let Some(worker) = self.recovery_worker.take() {
                let _ = worker.shutdown(std::time::Duration::from_secs(2));
            }
            let _ = stream.discard();
        }
        self.durable_revision = self.revision;
        self.queued_revision = self.revision;
        let _ = self.mark_saved_current();
        self.save_phase = crate::buffer::SavePhase::Idle;
        self.refresh_dirty();
        Ok(())
    }
}
