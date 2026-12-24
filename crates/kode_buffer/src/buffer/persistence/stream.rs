// @author kongweiguang
#![deny(unsafe_code)]

//! Exclusive recovery stream coordination, publication rotation, and discard barriers.

pub mod cleanup;
mod error;
mod open;
mod publication;
pub mod recovery;

pub use self::error::{RecoveryError, RecoveryResult};
pub(super) use self::open::{
    find_legacy_v2, find_legacy_v3, fingerprint_or_none, fresh_after_discard, has_magic,
};
pub(crate) use self::publication::{CleanupPolicy, PublicationGuard, Rotation};

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::buffer::piece_table::PieceTable;
use crate::{DocumentId, DocumentRevision, Edit, HistoryStateId};

use super::journal;
use super::manifest::{
    DiscardIntent, RecoveryManifest, RecoveryPaths, SaveOperationId, WalGeneration, read_manifest,
    write_manifest,
};
use super::recovery_id::RecoveryId;
use super::stream_lock::StreamLock;

#[derive(Clone, Debug)]
struct StreamState {
    manifest: RecoveryManifest,
    journal_present: bool,
    next_operation: Option<SaveOperationId>,
}

impl StreamState {
    fn new(manifest: RecoveryManifest, journal_present: bool) -> Self {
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
            journal_present,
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
    checkpoint_degraded: AtomicBool,
}

impl RecoveryStream {
    /// Opens a stream in the current user's recovery directory with a caller ID.
    pub fn open(target: &Path, id: DocumentId, recovery_id: RecoveryId) -> RecoveryResult<Self> {
        let paths = RecoveryPaths::for_document(target, id)?;
        Self::open_inner(target, id, paths, Some(recovery_id))
    }

    /// Opens a stream beneath an explicit root with a caller ID.
    pub fn open_with_root(
        root: &Path,
        target: &Path,
        id: DocumentId,
        recovery_id: RecoveryId,
    ) -> RecoveryResult<Self> {
        let paths = RecoveryPaths::with_root(root, target, id)?;
        Self::open_inner(target, id, paths, Some(recovery_id))
    }

    /// Reopens an existing stream, adopting its manifest ID when one exists.
    pub fn open_existing(target: &Path, id: DocumentId) -> RecoveryResult<Self> {
        let paths = RecoveryPaths::for_document(target, id)?;
        Self::open_inner(target, id, paths, None)
    }

    /// Opens lazily for a live buffer, seeding a new manifest at its current savepoint.
    pub(crate) fn open_existing_with_savepoint(
        target: &Path,
        id: DocumentId,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
    ) -> RecoveryResult<Self> {
        let paths = RecoveryPaths::for_document(target, id)?;
        Self::open_inner_with_savepoint(
            target,
            id,
            paths,
            None,
            Some((saved_rev, saved_history_state)),
        )
    }

    /// Reopens beneath an explicit root, adopting an existing manifest ID.
    pub fn open_existing_with_root(
        root: &Path,
        target: &Path,
        id: DocumentId,
    ) -> RecoveryResult<Self> {
        let paths = RecoveryPaths::with_root(root, target, id)?;
        Self::open_inner(target, id, paths, None)
    }

    fn open_inner(
        target: &Path,
        id: DocumentId,
        paths: RecoveryPaths,
        supplied_id: Option<RecoveryId>,
    ) -> RecoveryResult<Self> {
        Self::open_inner_with_savepoint(target, id, paths, supplied_id, None)
    }

    fn open_inner_with_savepoint(
        target: &Path,
        id: DocumentId,
        paths: RecoveryPaths,
        supplied_id: Option<RecoveryId>,
        savepoint: Option<(DocumentRevision, HistoryStateId)>,
    ) -> RecoveryResult<Self> {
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
        if let Some(manifest) = existing.as_ref()
            && supplied_id.is_some_and(|id| id != manifest.recovery_id())
        {
            return Err(RecoveryError::IdentityMismatch);
        }
        let baseline = fingerprint_or_none(target)?;
        let (manifest, journal_present) = match existing {
            Some(manifest) if savepoint.is_some() && manifest.discard().is_some() => {
                let fresh = fresh_after_discard(&manifest, baseline, savepoint)?;
                write_manifest(&paths.manifest_path(), &fresh, id)?;
                (fresh, false)
            }
            Some(manifest) => {
                let present = paths.journal_path(manifest.active_generation()).exists();
                (manifest, present)
            }
            None => {
                let recovery_id = match supplied_id {
                    Some(id) => id,
                    None => RecoveryId::generate()?,
                };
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
            state: Mutex::new(StreamState::new(manifest, journal_present)),
            operation: Mutex::new(()),
            admission: Mutex::new(()),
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

    /// Allocates a monotonic save/discard operation identity.
    pub fn next_operation(&self) -> RecoveryResult<SaveOperationId> {
        let mut state = self.lock_state()?;
        allocate_operation(&mut state)
    }

    /// Appends one edit transaction to the active generation in FIFO worker order.
    pub fn append_transaction(
        &self,
        revision: DocumentRevision,
        edits: &[Edit],
        current: &PieceTable,
    ) -> RecoveryResult<PathBuf> {
        let _operation = self.lock_operation()?;
        self.append_transaction_locked(revision, edits, current)
    }

    fn append_transaction_locked(
        &self,
        revision: DocumentRevision,
        edits: &[Edit],
        current: &PieceTable,
    ) -> RecoveryResult<PathBuf> {
        let mut state = self.lock_state()?;
        if state.manifest.discard().is_some() {
            return Err(RecoveryError::Discarded);
        }
        let path = self.paths.journal_path(state.manifest.active_generation());
        if !state.journal_present && revision.raw() <= state.manifest.saved_rev().raw() {
            return Err(RecoveryError::InvalidState(
                "a new generation cannot replay an already saved revision".to_string(),
            ));
        }
        let written = match journal::append_wal_file_at_baseline(
            &path,
            state.manifest.baseline(),
            state.manifest.saved_rev(),
            revision,
            edits,
            current,
        ) {
            Ok(written) => written,
            Err(error) if is_checkpoint_degraded(&error) => {
                // The delta append succeeded; only the optional compaction needs recovery.
                self.checkpoint_degraded.store(true, Ordering::Release);
                path
            }
            Err(error) => return Err(RecoveryError::Io(error)),
        };
        state.journal_present = true;
        Ok(written)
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
        match state.manifest.baseline() {
            Some(source) => {
                journal::append_discard_intent_file_with_source(&path, &intent, Some(source))?;
            }
            None => {
                journal::append_discard_intent(&self.target, self.id, &intent)?;
            }
        }
        let manifest = state.manifest.clone().with_discard(intent.clone());
        write_manifest(&self.paths.manifest_path(), &manifest, self.id)?;
        state.manifest = manifest;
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
}

fn allocate_operation(state: &mut StreamState) -> RecoveryResult<SaveOperationId> {
    let operation = state.next_operation.ok_or_else(|| {
        RecoveryError::InvalidState("save operation counter exhausted".to_string())
    })?;
    state.next_operation = operation.next();
    Ok(operation)
}

fn is_checkpoint_degraded(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|source| source.downcast_ref::<journal::CheckpointDegradedError>())
        .is_some()
}

fn remove_if_exists(path: &Path) -> RecoveryResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RecoveryError::Io(error)),
    }
}
