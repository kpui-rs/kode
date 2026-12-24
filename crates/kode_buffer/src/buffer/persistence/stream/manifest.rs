// @author kongweiguang
#![deny(unsafe_code)]

//! Authoritative manifest publication and stream-state reconciliation.

#[cfg(test)]
use std::sync::atomic::Ordering;

use super::super::journal;
use super::super::manifest::{
    ManifestWriteOptions, RecoveryManifest, read_manifest, write_manifest_with_options,
};
use super::super::recovery_id::RecoveryId;
use super::{RecoveryError, RecoveryResult, RecoveryStream, StreamState};

impl RecoveryStream {
    /// Atomically publishes `supersedes_recovery_id = Some(predecessor)` into this stream's
    /// manifest only after a full checkpoint has been durably written to its active WAL.
    pub fn record_supersedes(&self, predecessor: RecoveryId) -> RecoveryResult<()> {
        let _admission = self.lock_admission()?;
        let _operation = self.lock_operation()?;
        let mut state = self.lock_state()?;
        self.reconcile_manifest_if_unresolved(&mut state)?;
        if state.discarded || state.manifest.discard().is_some() {
            return Err(RecoveryError::Discarded);
        }
        if predecessor == state.manifest.recovery_id() {
            return Err(RecoveryError::InvalidState(
                "recovery stream cannot supersede itself".to_string(),
            ));
        }
        if state.manifest.supersedes_recovery_id() == Some(predecessor) {
            return Ok(());
        }
        let active_journal = self.paths.journal_path(state.manifest.active_generation());
        if !state.journal_present || !journal::journal_has_records(&active_journal)? {
            return Err(RecoveryError::InvalidState(
                "cannot record supersession before successor checkpoint is durable".to_string(),
            ));
        }
        let _graph_lock = acquire_supersession_lock(self.paths.directory())?;
        super::open::reject_supersession_cycle(
            self.paths.directory(),
            &self.target,
            state.manifest.recovery_id(),
            predecessor,
        )?;
        let manifest = state
            .manifest
            .clone()
            .with_supersedes_recovery_id(predecessor);
        self.publish_manifest_locked(&mut state, manifest)
    }

    /// Publishes a manifest and reconciles memory with the authoritative disk state.
    pub(super) fn publish_manifest_locked(
        &self,
        state: &mut StreamState,
        manifest: RecoveryManifest,
    ) -> RecoveryResult<()> {
        let path = self.paths.manifest_path();
        let result =
            write_manifest_with_options(&path, &manifest, self.id, self.manifest_write_options());
        let reread = self.read_manifest_after_publish(&path);
        match (result, reread) {
            (Ok(()), Ok(Some(authoritative))) => {
                state.manifest = authoritative;
                state.manifest_unresolved = false;
                state.discarded = state.manifest.discard().is_some();
                Ok(())
            }
            (Ok(()), Ok(None) | Err(_)) => {
                state.manifest_unresolved = true;
                Err(RecoveryError::ManifestDurabilityUncertain)
            }
            (Err(error), Ok(Some(authoritative))) => {
                state.manifest = authoritative;
                state.manifest_unresolved = false;
                state.discarded = state.manifest.discard().is_some();
                Err(error.into())
            }
            (Err(error), Ok(None) | Err(_)) => {
                state.manifest_unresolved = true;
                Err(error.into())
            }
        }
    }

    /// Reconciles an unresolved manifest from disk before any admission continues.
    pub(super) fn reconcile_manifest_if_unresolved(
        &self,
        state: &mut StreamState,
    ) -> RecoveryResult<()> {
        if !state.manifest_unresolved {
            return Ok(());
        }
        let Some(authoritative) = read_manifest(&self.paths.manifest_path()).ok().flatten() else {
            return Err(RecoveryError::ManifestDurabilityUncertain);
        };
        if authoritative.recovery_id() != state.manifest.recovery_id() {
            return Err(RecoveryError::IdentityMismatch);
        }
        state.manifest = authoritative;
        state.manifest_unresolved = false;
        state.discarded = state.manifest.discard().is_some();
        state.journal_present = self
            .paths
            .journal_path(state.manifest.active_generation())
            .exists();
        Ok(())
    }

    /// Publishes a manifest outside an existing state critical section.
    pub(super) fn publish_manifest(
        &self,
        manifest: RecoveryManifest,
    ) -> RecoveryResult<RecoveryManifest> {
        let mut state = self.lock_state()?;
        self.publish_manifest_locked(&mut state, manifest)?;
        Ok(state.manifest.clone())
    }

    #[cfg(test)]
    fn manifest_write_options(&self) -> ManifestWriteOptions {
        match self.manifest_failure.swap(0, Ordering::AcqRel) {
            1 => ManifestWriteOptions {
                fail_dir_sync: true,
                fail_backup_cleanup: false,
            },
            2 => ManifestWriteOptions {
                fail_dir_sync: false,
                fail_backup_cleanup: true,
            },
            _ => ManifestWriteOptions::default(),
        }
    }

    #[cfg(not(test))]
    fn manifest_write_options(&self) -> ManifestWriteOptions {
        ManifestWriteOptions::default()
    }

    /// Arms a post-replace manifest directory-sync failure.
    #[cfg(test)]
    pub(crate) fn fail_next_manifest_dir_sync(&self) {
        self.manifest_failure.store(1, Ordering::Release);
    }

    /// Arms a manifest backup-cleanup failure.
    #[cfg(test)]
    pub(crate) fn fail_next_manifest_backup_cleanup(&self) {
        self.manifest_failure.store(2, Ordering::Release);
    }

    /// Arms a failure of the authoritative post-publication manifest reread.
    #[cfg(test)]
    pub(crate) fn fail_next_manifest_reread(&self) {
        self.manifest_reread_failure.store(true, Ordering::Release);
    }

    #[cfg(test)]
    fn read_manifest_after_publish(
        &self,
        path: &std::path::Path,
    ) -> std::io::Result<Option<RecoveryManifest>> {
        if self.manifest_reread_failure.swap(false, Ordering::AcqRel) {
            return Err(std::io::Error::other("injected manifest reread failure"));
        }
        read_manifest(path)
    }

    #[cfg(not(test))]
    fn read_manifest_after_publish(
        &self,
        path: &std::path::Path,
    ) -> std::io::Result<Option<RecoveryManifest>> {
        read_manifest(path)
    }
}

/// Acquires the target-directory exclusive OS lock serializing supersession graph checks and writes.
fn acquire_supersession_lock(
    directory: &std::path::Path,
) -> RecoveryResult<super::super::stream_lock::StreamLock> {
    let lock_path = directory.join("supersession.lock");
    for attempt in 0..25_u8 {
        match super::super::stream_lock::StreamLock::acquire(&lock_path) {
            Ok(lock) => return Ok(lock),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && attempt < 24 => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                return Err(RecoveryError::InvalidState(
                    "supersession graph lock is contended".to_string(),
                ));
            }
            Err(error) => return Err(RecoveryError::Io(error)),
        }
    }
    Err(RecoveryError::InvalidState(
        "supersession graph lock is contended".to_string(),
    ))
}
