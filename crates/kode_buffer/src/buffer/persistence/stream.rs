// @author kongweiguang
#![deny(unsafe_code)]

//! Exclusive recovery stream coordination, publication rotation, and discard barriers.

mod append;
mod baseline;
pub mod cleanup;
mod error;
mod fallback;
mod manifest;
mod open;
mod publication;
pub mod recovery;

pub use self::error::{RecoveryError, RecoveryResult};
pub use self::open::RecoveryCandidate;
pub(super) use self::open::{
    discover_recovery_candidates, find_legacy_v2, find_legacy_v3, fingerprint_or_none, has_magic,
};
pub(crate) use self::publication::{CleanupPolicy, PublicationGuard, Rotation};

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::atomic::{AtomicU8, AtomicU64};
use std::sync::{Mutex, MutexGuard};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{DocumentId, DocumentRevision, HistoryStateId};

use super::journal;
use super::manifest::{
    DiscardIntent, RecoveryManifest, RecoveryPaths, SaveOperationId, WalGeneration,
    default_recovery_root, read_manifest, write_manifest,
};
use super::recovery_id::RecoveryId;
use super::stream_lock::StreamLock;

#[derive(Clone, Copy, Debug)]
pub(super) struct StreamFlags {
    journal_present: bool,
    discarded: bool,
}

#[derive(Clone, Debug)]
pub(super) struct StreamState {
    manifest: RecoveryManifest,
    journal_present: bool,
    discarded: bool,
    manifest_unresolved: bool,
    next_operation: Option<SaveOperationId>,
}

impl StreamState {
    fn new(manifest: RecoveryManifest, flags: StreamFlags) -> Self {
        let pending = manifest
            .pending_save()
            .map_or(0, |intent| intent.save_operation_id().raw());
        let discard = manifest
            .discard()
            .map_or(0, |intent| intent.save_operation_id().raw());
        let next = pending
            .max(discard)
            .checked_add(1)
            .map(SaveOperationId::new);
        Self {
            manifest,
            journal_present: flags.journal_present,
            discarded: flags.discarded,
            manifest_unresolved: false,
            next_operation: next,
        }
    }
}

/// One locked document stream. The lock is held until this value is dropped.
#[derive(Debug)]
pub struct RecoveryStream {
    id: DocumentId,
    target: PathBuf,
    paths: RecoveryPaths,
    _lock: StreamLock,
    state: Mutex<StreamState>,
    operation: Mutex<()>,
    admission: Mutex<()>,
    append_cache: Mutex<Option<journal::AppendCache>>,
    #[cfg(test)]
    fail_next_sync: AtomicU8,
    #[cfg(test)]
    manifest_failure: AtomicU8,
    #[cfg(test)]
    manifest_reread_failure: AtomicBool,
    #[cfg(test)]
    compaction_threshold: AtomicU64,
    checkpoint_degraded: AtomicBool,
}

impl RecoveryStream {
    /// Opens an exact stream in the current user's recovery directory.
    pub fn open(target: &Path, id: DocumentId, recovery_id: RecoveryId) -> RecoveryResult<Self> {
        let paths = RecoveryPaths::for_stream(&default_recovery_root()?, target, id, recovery_id)?;
        Self::open_inner(target, id, paths, recovery_id)
    }

    /// Opens an exact stream beneath an explicit root with a caller ID.
    pub fn open_with_root(
        root: &Path,
        target: &Path,
        id: DocumentId,
        recovery_id: RecoveryId,
    ) -> RecoveryResult<Self> {
        let paths = RecoveryPaths::for_stream(root, target, id, recovery_id)?;
        Self::open_inner(target, id, paths, recovery_id)
    }

    /// Discovers one unambiguous target lineage or starts a fresh independent stream.
    pub fn open_existing(target: &Path, id: DocumentId) -> RecoveryResult<Self> {
        Self::open_existing_with_root(&default_recovery_root()?, target, id)
    }

    /// Creates a fresh lazy stream bound to the fingerprint captured at document open.
    pub(crate) fn open_fresh_with_savepoint(
        target: &Path,
        id: DocumentId,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
        baseline: Option<FileFingerprint>,
    ) -> RecoveryResult<Self> {
        let recovery_id = RecoveryId::generate_os()?;
        let paths = RecoveryPaths::for_stream(&default_recovery_root()?, target, id, recovery_id)?;
        Self::open_inner_with_savepoint(
            target,
            id,
            paths,
            recovery_id,
            Some((saved_rev, saved_history_state)),
            Some(baseline),
        )
    }

    /// Opens one unlocked candidate, starts fresh when none exists, or reports ambiguity.
    pub fn open_existing_with_root(
        root: &Path,
        target: &Path,
        id: DocumentId,
    ) -> RecoveryResult<Self> {
        let candidates = discover_recovery_candidates(root, target, id)?;
        let [candidate] = candidates.as_slice() else {
            if candidates.is_empty() {
                return Self::open_fresh_root(root, target, id);
            }
            return Err(RecoveryError::RecoveryRequired);
        };
        if candidate.is_locked() {
            return Self::open_fresh_root(root, target, id);
        }
        let recovery_id = candidate.recovery_id();
        let paths = RecoveryPaths::for_stream(root, target, id, recovery_id)?;
        match Self::open_inner(target, id, paths, recovery_id) {
            Err(RecoveryError::StreamLocked(_)) => Self::open_fresh_root(root, target, id),
            result => result,
        }
    }

    /// Starts a new identity without adopting or clearing any older lineage.
    fn open_fresh_root(root: &Path, target: &Path, id: DocumentId) -> RecoveryResult<Self> {
        let recovery_id = RecoveryId::generate_os()?;
        let paths = RecoveryPaths::for_stream(root, target, id, recovery_id)?;
        Self::open_inner(target, id, paths, recovery_id)
    }

    fn open_inner(
        target: &Path,
        id: DocumentId,
        paths: RecoveryPaths,
        recovery_id: RecoveryId,
    ) -> RecoveryResult<Self> {
        Self::open_inner_with_savepoint(target, id, paths, recovery_id, None, None)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "Baseline validation, legacy detection, and manifest initialization share one open transaction."
    )]
    fn open_inner_with_savepoint(
        target: &Path,
        id: DocumentId,
        paths: RecoveryPaths,
        recovery_id: RecoveryId,
        savepoint: Option<(DocumentRevision, HistoryStateId)>,
        baseline_override: Option<Option<FileFingerprint>>,
    ) -> RecoveryResult<Self> {
        if savepoint.is_some()
            && baseline_override
                .is_some_and(|expected| fingerprint_or_none(target).ok() != Some(expected))
        {
            return Err(RecoveryError::BaselineMismatch);
        }
        paths.create_directory()?;
        let lock = match StreamLock::acquire(&paths.lock_path()) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(RecoveryError::StreamLocked(paths.lock_path()));
            }
            Err(error) => return Err(RecoveryError::Io(error)),
        };
        if let Some(path) = find_legacy_v2(target, id, &paths)? {
            return Err(RecoveryError::LegacyV2ConfirmationRequired(path));
        }
        let existing = read_manifest(&paths.manifest_path())?;
        let discarded = false;
        if let Some(manifest) = existing.as_ref() {
            if manifest.recovery_id() != recovery_id {
                return Err(RecoveryError::IdentityMismatch);
            }
            if manifest.discard().is_some() {
                return Err(RecoveryError::Discarded);
            }
            if savepoint.is_some() {
                return Err(RecoveryError::IdentityMismatch);
            }
            let active = paths.journal_path(manifest.active_generation());
            match journal::generation_has_discard(&active) {
                Ok(true) => return Err(RecoveryError::Discarded),
                Ok(false) => {}
                Err(error) if journal::is_incomplete_header(&error) => {}
                Err(error) => return Err(journal::recovery_error(&active, error)),
            }
        }
        let baseline = match baseline_override {
            Some(baseline) => baseline,
            None => fingerprint_or_none(target)?,
        };
        let (manifest, journal_present) = match existing {
            Some(manifest) => {
                let present = paths.journal_path(manifest.active_generation()).exists();
                (manifest, present)
            }
            None => {
                let manifest = match savepoint {
                    Some((revision, history)) => RecoveryManifest::at_savepoint(
                        recovery_id,
                        baseline,
                        WalGeneration::FIRST,
                        revision,
                        history,
                    ),
                    None => RecoveryManifest::new(recovery_id, baseline),
                };
                let mut present = false;
                if let Some(legacy) = find_legacy_v3(target, id, &paths)? {
                    let generation = paths.journal_path(WalGeneration::FIRST);
                    let _ = journal::rotate_generation(
                        &legacy,
                        &generation,
                        baseline,
                        savepoint.map_or(DocumentRevision::INITIAL, |value| value.0),
                    )?;
                    present = true;
                }
                write_manifest(&paths.manifest_path(), &manifest, id)?;
                (manifest, present)
            }
        };
        Ok(Self {
            id,
            target: target.to_path_buf(),
            paths,
            _lock: lock,
            state: Mutex::new(StreamState::new(
                manifest,
                StreamFlags {
                    journal_present,
                    discarded,
                },
            )),
            operation: Mutex::new(()),
            admission: Mutex::new(()),
            append_cache: Mutex::new(None),
            #[cfg(test)]
            fail_next_sync: AtomicU8::new(0),
            #[cfg(test)]
            manifest_failure: AtomicU8::new(0),
            #[cfg(test)]
            manifest_reread_failure: AtomicBool::new(false),
            #[cfg(test)]
            compaction_threshold: AtomicU64::new(journal::COMPACTION_THRESHOLD_BYTES),
            checkpoint_degraded: AtomicBool::new(false),
        })
    }

    #[must_use]
    /// Returns the stable document ID.
    pub const fn document_id(&self) -> DocumentId {
        self.id
    }
    #[must_use]
    /// Returns the target document path.
    pub fn target(&self) -> &Path {
        &self.target
    }
    #[must_use]
    /// Returns the resolved per-user paths.
    pub const fn paths(&self) -> &RecoveryPaths {
        &self.paths
    }
    #[must_use]
    /// Returns the stream identity.
    pub fn recovery_id(&self) -> RecoveryId {
        self.state.lock().map_or_else(
            |_| RecoveryId::from_bytes([0; 16]),
            |state| state.manifest.recovery_id(),
        )
    }
    #[must_use]
    /// Returns a snapshot of the current manifest.
    pub fn manifest(&self) -> RecoveryManifest {
        self.state.lock().map_or_else(
            |_| RecoveryManifest::new(RecoveryId::from_bytes([0; 16]), None),
            |state| state.manifest.clone(),
        )
    }
    #[must_use]
    /// Returns the active generation journal path, whether or not it currently exists.
    pub fn journal_path(&self) -> PathBuf {
        self.state.lock().map_or_else(
            |_| self.paths.journal_path(WalGeneration::FIRST),
            |state| self.paths.journal_path(state.manifest.active_generation()),
        )
    }

    /// Returns whether a durable delta is waiting for checkpoint compaction recovery.
    #[must_use]
    pub fn checkpoint_degraded(&self) -> bool {
        self.checkpoint_degraded.load(Ordering::Acquire)
    }

    /// Clears the checkpoint barrier after the exact failed phase succeeds.
    pub(crate) fn clear_checkpoint_degraded(&self) {
        self.checkpoint_degraded.store(false, Ordering::Release);
    }

    /// Returns whether either the manifest or WAL contains a terminal tombstone.
    pub(crate) fn is_discarded(&self) -> bool {
        self.state.lock().map_or(true, |state| state.discarded)
    }

    /// Allocates a monotonic save/discard operation identity.
    pub fn next_operation(&self) -> RecoveryResult<SaveOperationId> {
        let mut state = self.lock_state()?;
        self.reconcile_manifest_if_unresolved(&mut state)?;
        allocate_operation(&mut state)
    }

    /// Returns whether a failed manifest reread still blocks admission.
    #[must_use]
    pub fn manifest_unresolved(&self) -> bool {
        self.state
            .lock()
            .map_or(true, |state| state.manifest_unresolved)
    }

    /// Persists an explicit discard intent and manifest barrier without deleting files.
    pub fn persist_discard_intent(&self) -> RecoveryResult<DiscardIntent> {
        self.discard_inner(false)
    }

    /// Persists an explicit discard intent before removing any generation file.
    pub fn discard(&self) -> RecoveryResult<DiscardIntent> {
        self.discard_inner(true)
    }

    fn discard_inner(&self, cleanup: bool) -> RecoveryResult<DiscardIntent> {
        let _admission = self.lock_admission()?;
        let _operation = self.lock_operation()?;
        let mut state = self.lock_state()?;
        let operation = allocate_operation(&mut state)?;
        let intent = DiscardIntent::new(
            state.manifest.recovery_id(),
            operation,
            state.manifest.active_generation(),
            state.manifest.saved_rev(),
            state.manifest.saved_history_state(),
        );
        let path = self.paths.journal_path(intent.generation());
        self.invalidate_append_cache()?;
        journal::append_discard_intent_file_with_source(&path, &intent, state.manifest.baseline())
            .map_err(|error| journal::recovery_error(&path, error))?;
        state.discarded = true;
        let manifest = state.manifest.clone().with_discard(intent.clone());
        self.publish_manifest_locked(&mut state, manifest)?;
        if cleanup {
            remove_if_exists(&path)?;
            state.journal_present = false;
        }
        Ok(intent)
    }

    fn lock_state(&self) -> RecoveryResult<MutexGuard<'_, StreamState>> {
        self.state.lock().map_err(|_| {
            RecoveryError::InvalidState("recovery stream state is poisoned".to_string())
        })
    }

    fn lock_operation(&self) -> RecoveryResult<MutexGuard<'_, ()>> {
        self.operation.lock().map_err(|_| {
            RecoveryError::InvalidState("recovery stream operation is poisoned".to_string())
        })
    }

    /// Arms the production append path to fail after frames are written but before sync.
    #[cfg(test)]
    pub(crate) fn fail_next_append_sync(&self) {
        self.fail_next_sync.store(1, Ordering::Release);
    }

    /// Arms a checkpoint post-replace directory-sync failure.
    #[cfg(test)]
    pub(crate) fn fail_next_checkpoint_dir_sync(&self) {
        self.fail_next_sync.store(3, Ordering::Release);
    }

    /// Overrides the compaction threshold for a deterministic production-path test.
    #[cfg(test)]
    pub(crate) fn set_compaction_threshold_for_test(&self, bytes: u64) {
        self.compaction_threshold.store(bytes, Ordering::Release);
    }

    #[cfg(test)]
    fn compaction_threshold(&self) -> u64 {
        self.compaction_threshold.load(Ordering::Acquire)
    }

    #[cfg(not(test))]
    fn compaction_threshold(&self) -> u64 {
        journal::COMPACTION_THRESHOLD_BYTES
    }

    /// Arms a parent-directory failure after a new WAL file has been flushed.
    #[cfg(test)]
    pub(crate) fn fail_next_append_dir_sync(&self) {
        self.fail_next_sync.store(2, Ordering::Release);
    }

    /// Arms a post-commit metadata failure after the frame group is durable.
    #[cfg(test)]
    pub(crate) fn fail_next_append_metadata(&self) {
        self.fail_next_sync.store(4, Ordering::Release);
    }

    #[cfg(test)]
    fn take_append_sync_failure(&self) -> u8 {
        self.fail_next_sync.swap(0, Ordering::AcqRel)
    }

    #[cfg(not(test))]
    fn take_append_sync_failure(&self) -> u8 {
        0
    }

    /// Drops validated append state after any out-of-band generation mutation.
    pub(super) fn invalidate_append_cache(&self) -> RecoveryResult<()> {
        let mut cache = self.append_cache.lock().map_err(|_| {
            RecoveryError::InvalidState("recovery append cache is poisoned".to_string())
        })?;
        *cache = None;
        Ok(())
    }
}

fn allocate_operation(state: &mut StreamState) -> RecoveryResult<SaveOperationId> {
    let operation = state.next_operation.ok_or_else(|| {
        RecoveryError::InvalidState("save operation counter exhausted".to_string())
    })?;
    state.next_operation = operation.next();
    Ok(operation)
}

fn remove_if_exists(path: &Path) -> RecoveryResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RecoveryError::Io(error)),
    }
}
