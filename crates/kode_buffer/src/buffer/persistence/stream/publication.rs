// @author kongweiguang
#![deny(unsafe_code)]

//! Serialized save intent, generation rotation, and policy-driven cleanup.

use std::path::PathBuf;
use std::sync::MutexGuard;
use std::time::Duration;

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::persistence::journal;
use crate::buffer::persistence::manifest::{
    ContentDigest, SaveIntent, WalGeneration, write_manifest,
};
use crate::buffer::persistence::worker::RecoveryWorker;

use super::{RecoveryError, RecoveryResult, RecoveryStream, remove_if_exists};

impl RecoveryStream {
    /// Starts the serialized publication critical section without a worker barrier.
    #[cfg(test)]
    pub(crate) fn begin_publication(&self) -> RecoveryResult<PublicationGuard<'_>> {
        self.begin_publication_with_worker(None)
    }

    /// Blocks new admissions, drains accepted work, then enters the publication critical section.
    pub(crate) fn begin_publication_with_worker(
        &self,
        worker: Option<&RecoveryWorker>,
    ) -> RecoveryResult<PublicationGuard<'_>> {
        let admission = self.lock_admission()?;
        if let Some(worker) = worker {
            worker
                .flush_timeout(Duration::from_secs(5))
                .map_err(RecoveryError::Queue)?;
        }
        let operation = self.lock_operation()?;
        Ok(PublicationGuard {
            stream: self,
            _operation: operation,
            _admission: admission,
        })
    }

    /// Acquires the edit-admission gate without acquiring the worker execution gate.
    pub(crate) fn admission(&self) -> RecoveryResult<MutexGuard<'_, ()>> {
        self.lock_admission()
    }

    pub(crate) fn lock_admission(&self) -> RecoveryResult<MutexGuard<'_, ()>> {
        self.admission.lock().map_err(|_| {
            RecoveryError::InvalidState("recovery stream admission is poisoned".to_string())
        })
    }
}

/// Cleanup choices are explicit so callers cannot accidentally combine conflicting booleans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CleanupPolicy {
    /// Keep the old generation for a remap/durability retry.
    PreserveForRemap,
    /// Retire the old generation and remove an empty new generation.
    RetireOldAndEmpty,
}

/// A serialized save publication and generation rotation critical section.
pub(crate) struct PublicationGuard<'a> {
    pub(super) stream: &'a RecoveryStream,
    pub(super) _operation: MutexGuard<'a, ()>,
    pub(super) _admission: MutexGuard<'a, ()>,
}

/// A manifest-published rotation receipt used by save reconciliation and cleanup.
#[derive(Clone, Debug)]
pub(crate) struct Rotation {
    pub(crate) old_generation: WalGeneration,
    pub(crate) new_generation: WalGeneration,
    pub(crate) old_path: PathBuf,
    pub(crate) new_path: PathBuf,
    pub(crate) copied_groups: u64,
}

impl PublicationGuard<'_> {
    /// Writes the journal intent first and then the pending manifest entry.
    pub(crate) fn persist_save_intent(&self, intent: &SaveIntent) -> RecoveryResult<()> {
        let mut state = self.stream.lock_state()?;
        if state.manifest.active_generation() != intent.old_generation()
            || state.manifest.recovery_id() != intent.recovery_id()
        {
            return Err(RecoveryError::InvalidState(
                "save intent does not match the active stream generation".to_string(),
            ));
        }
        let path = self.stream.paths.journal_path(intent.old_generation());
        journal::append_save_intent_file(&path, intent)?;
        state.journal_present = true;
        let manifest = state.manifest.clone().with_pending_save(intent.clone());
        write_manifest(
            &self.stream.paths.manifest_path(),
            &manifest,
            self.stream.id,
        )?;
        state.manifest = manifest;
        Ok(())
    }

    /// Adds the revalidated file identity to the pending intent without rotating early.
    pub(crate) fn mark_published(&self, identity: FileFingerprint) -> RecoveryResult<()> {
        let mut state = self.stream.lock_state()?;
        let manifest = state.manifest.clone().with_expected_identity(identity);
        write_manifest(
            &self.stream.paths.manifest_path(),
            &manifest,
            self.stream.id,
        )?;
        state.manifest = manifest;
        Ok(())
    }

    /// Writes a new generation, then atomically points the manifest to it.
    pub(crate) fn rotate(
        &self,
        identity: FileFingerprint,
        digest: ContentDigest,
    ) -> RecoveryResult<Rotation> {
        let mut state = self.stream.lock_state()?;
        let intent = state.manifest.pending_save().cloned().ok_or_else(|| {
            RecoveryError::InvalidState("rotation requires a durable save intent".to_string())
        })?;
        if state.manifest.active_generation() != intent.old_generation() {
            return Err(RecoveryError::InvalidState(
                "save intent generation is no longer active".to_string(),
            ));
        }
        let old_path = self.stream.paths.journal_path(intent.old_generation());
        let mut new_generation = intent.old_generation().next().ok_or_else(|| {
            RecoveryError::InvalidState("recovery generation counter exhausted".to_string())
        })?;
        let mut new_path = self.stream.paths.journal_path(new_generation);
        while new_path.exists() {
            new_generation = new_generation.next().ok_or_else(|| {
                RecoveryError::InvalidState("recovery generation counter exhausted".to_string())
            })?;
            new_path = self.stream.paths.journal_path(new_generation);
        }
        let receipt =
            journal::rotate_generation(&old_path, &new_path, Some(identity), intent.saved_rev())?;
        let manifest = state.manifest.clone().with_rotation(
            new_generation,
            Some(identity),
            intent.saved_rev(),
            intent.saved_history_state(),
            digest,
        );
        // This is the commit point: old cleanup is forbidden before this write succeeds.
        write_manifest(
            &self.stream.paths.manifest_path(),
            &manifest,
            self.stream.id,
        )?;
        state.manifest = manifest;
        state.journal_present = true;
        self.stream
            .checkpoint_degraded
            .store(false, std::sync::atomic::Ordering::Release);
        Ok(Rotation {
            old_generation: intent.old_generation(),
            new_generation,
            old_path,
            new_path: receipt.path,
            copied_groups: receipt.copied_groups,
        })
    }

    /// Retires only non-active generations after the manifest commit point.
    pub(crate) fn cleanup(&self, rotation: &Rotation, policy: CleanupPolicy) -> RecoveryResult<()> {
        let mut state = self.stream.lock_state()?;
        if state.manifest.active_generation() != rotation.new_generation {
            return Err(RecoveryError::InvalidState(
                "cleanup refused because the manifest changed".to_string(),
            ));
        }
        if policy == CleanupPolicy::RetireOldAndEmpty
            && rotation.old_generation != rotation.new_generation
        {
            remove_if_exists(&rotation.old_path)?;
        }
        if policy == CleanupPolicy::RetireOldAndEmpty
            && rotation.copied_groups == 0
            && !journal::journal_has_records(&rotation.new_path)?
        {
            remove_if_exists(&rotation.new_path)?;
            state.journal_present = false;
        }
        Ok(())
    }
}
