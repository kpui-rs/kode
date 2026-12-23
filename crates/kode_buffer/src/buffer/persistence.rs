// @author kongweiguang

//! Encoding, delta recovery, and revision-aware durable save coordination.

mod encoding;
mod journal;
mod save;

pub use save::{SaveCompletion, SaveFaultPoint, SaveFaults, SaveHooks, SaveSession};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{BufferIoResult, SaveOutcome};

pub(super) use self::encoding::{detect_document_with_encoding, detect_document_with_policy};
pub(super) use self::journal::{append_wal, journal_path, load_wal};
pub(super) use self::save::{prepare_save, reconcile_save, retry_remap};

/// Returns a stable file fingerprint for save adoption and recovery rebasing.
pub(crate) fn file_fingerprint(
    path: &std::path::Path,
    file_size: u64,
) -> std::io::Result<FileFingerprint> {
    encoding::file_fingerprint(path, file_size)
}

impl crate::buffer::TextBuffer {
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
