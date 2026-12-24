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
mod save;
#[cfg(test)]
#[path = "persistence/save_recovery_tests.rs"]
mod save_recovery_tests;
pub mod stream;
pub mod stream_lock;
#[cfg(test)]
#[path = "persistence/stream_tests.rs"]
mod stream_tests;
pub mod worker;

pub use manifest::{
    ContentDigest, DiscardIntent, RecoveryManifest, RecoveryPaths, RecoveryStatus, SaveIntent,
    SaveOperationId, WalGeneration, default_recovery_root, recovery_root_with, workspace_hash,
};
pub use recovery_id::{FillRandom, ParseRecoveryIdError, RecoveryId};
pub use save::{SaveCompletion, SaveFaultPoint, SaveFaults, SaveHooks, SaveSession};
pub use stream::cleanup::{CleanupReport, cleanup_stale_directory};
pub use stream::recovery::RecoveryReport;
pub use stream::{RecoveryError, RecoveryResult, RecoveryStream};
pub use stream_lock::StreamLock;
pub use worker::{
    MAX_RECOVERY_QUEUE_BYTES, RECOVERY_QUEUE_BUDGET_BYTES, RecoveryQueueError, RecoveryTask,
    RecoveryWorker, RecoveryWorkerStatus,
};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{BufferError, BufferIoResult, SaveOutcome};

pub(super) use self::encoding::{detect_document_with_encoding, detect_document_with_policy};
pub(super) use self::journal::journal_path;
pub(super) use self::save::{prepare_save, reconcile_save, retry_remap};
pub(crate) use self::worker::{WalTask, recovery_transaction_bytes};

/// Maps a recovery coordination failure without discarding its typed category.
pub(crate) fn recovery_to_buffer(error: RecoveryError) -> BufferError {
    match error {
        RecoveryError::StreamLocked(_) => BufferError::StreamLocked,
        RecoveryError::LegacyV2ConfirmationRequired(_) => BufferError::RecoveryConfirmationRequired,
        RecoveryError::Queue(error) => queue_to_buffer(&error),
        RecoveryError::Io(_)
        | RecoveryError::IdentityMismatch
        | RecoveryError::InvalidState(_)
        | RecoveryError::Discarded
        | RecoveryError::RecoveryRequired => BufferError::IoFailure,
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

/// Returns a stable file fingerprint for save adoption and recovery rebasing.
pub(crate) fn file_fingerprint(
    path: &std::path::Path,
    file_size: u64,
) -> std::io::Result<FileFingerprint> {
    encoding::file_fingerprint(path, file_size)
}

impl crate::buffer::TextBuffer {
    /// Opens the lazy per-user stream and its worker before the first disk edit.
    pub(crate) fn ensure_recovery(&mut self) -> BufferIoResult<std::sync::Arc<RecoveryStream>> {
        if let Some(stream) = self.recovery_stream.as_ref() {
            return Ok(std::sync::Arc::clone(stream));
        }
        let path = self.metadata.path.clone().ok_or(BufferError::IoFailure)?;
        let stream = std::sync::Arc::new(
            RecoveryStream::open_existing_with_savepoint(
                &path,
                self.id,
                self.revision,
                self.current_state,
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
        if self.metadata.path.is_some() {
            self.ensure_recovery()?;
            self.flush_recovery()?;
        }
        let session = prepare_save(self)?;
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
}
