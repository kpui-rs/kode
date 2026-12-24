// @author kongweiguang
#![deny(unsafe_code)]

//! Recoverable discard barrier publication, retry cleanup, and checkpoint restoration.

use std::fs;
use std::io;
use std::path::Path;

use crate::DocumentRevision;
use crate::buffer::piece_table::PieceTable;

use super::super::journal;
use super::super::manifest::DiscardIntent;
use super::{RecoveryError, RecoveryResult, RecoveryStream, allocate_operation};

impl RecoveryStream {
    /// Returns whether either the manifest or WAL contains a terminal tombstone.
    pub(crate) fn is_discarded(&self) -> bool {
        self.state.lock().map_or(true, |state| {
            state.discarded || state.manifest_discarded || state.manifest.discard().is_some()
        })
    }

    /// Returns whether the active generation WAL file still requires cleanup.
    pub(crate) fn has_pending_journal_cleanup(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.journal_present)
    }

    /// Returns whether this stream has any durable discard marker in manifest or active WAL.
    pub(crate) fn has_durable_discard_intent(&self) -> bool {
        let Ok(state) = self.state.lock() else {
            return true;
        };
        if state.discarded
            || state.manifest_discarded
            || state.manifest.discard().is_some()
            || state.pending_discard.is_some()
        {
            return true;
        }
        let path = self.paths.journal_path(state.manifest.active_generation());
        matches!(journal::generation_has_discard(&path), Ok(true))
    }

    /// Writes a full checkpoint snapshot of `table` at `revision` onto a fresh recovery stream.
    pub(crate) fn persist_checkpoint(
        &self,
        revision: DocumentRevision,
        table: &PieceTable,
    ) -> RecoveryResult<()> {
        let _operation = self.lock_operation()?;
        let mut state = self.lock_state()?;
        let path = self.paths.journal_path(state.manifest.active_generation());
        let base = DocumentRevision::new(revision.raw().saturating_sub(1));
        let mut cache = None;
        journal::append_wal_file_at_baseline(
            &path,
            state.manifest.baseline(),
            base,
            revision,
            &[],
            table,
            &mut cache,
            0,
            0,
        )
        .map_err(|error| journal::recovery_error(&path, error))?;
        state.journal_present = true;
        Ok(())
    }

    /// Persists an explicit discard intent and manifest barrier without deleting files.
    pub fn persist_discard_intent(&self) -> RecoveryResult<DiscardIntent> {
        self.discard_inner(false)
    }

    /// Persists an explicit discard intent before removing any generation file.
    pub fn discard(&self) -> RecoveryResult<DiscardIntent> {
        self.discard_inner(true)
    }

    /// Executes the discard barrier without setting `discarded` before manifest publication.
    ///
    /// Tracks `manifest_discarded` and `journal_present` separately so retrying after either a
    /// manifest publication error or a WAL removal error finishes only the remaining step.
    fn discard_inner(&self, cleanup: bool) -> RecoveryResult<DiscardIntent> {
        let _admission = self.lock_admission()?;
        let _operation = self.lock_operation()?;
        let mut state = self.lock_state()?;
        self.reconcile_manifest_if_unresolved(&mut state)?;
        let manifest_discarded = state.manifest_discarded || state.manifest.discard().is_some();
        let intent = if let Some(existing) = state.manifest.discard().cloned() {
            state.manifest_discarded = true;
            state.discarded = true;
            state.pending_discard = None;
            existing
        } else if let Some(pending) = state.pending_discard.clone() {
            pending
        } else {
            let op = allocate_operation(&mut state)?;
            DiscardIntent::new(
                state.manifest.recovery_id(),
                op,
                state.manifest.active_generation(),
                state.manifest.saved_rev(),
                state.manifest.saved_history_state(),
            )
        };
        let path = self.paths.journal_path(intent.generation());
        if !manifest_discarded {
            self.invalidate_append_cache()?;
            if !matches!(journal::generation_has_discard(&path), Ok(true)) {
                journal::append_discard_intent_file_with_source(
                    &path,
                    &intent,
                    state.manifest.baseline(),
                )
                .map_err(|error| journal::recovery_error(&path, error))?;
                state.journal_present = true;
            }
            state.pending_discard = Some(intent.clone());
            let manifest = state.manifest.clone().with_discard(intent.clone());
            self.publish_manifest_locked(&mut state, manifest)?;
            state.manifest_discarded = state.manifest.discard().is_some();
            state.discarded = state.manifest_discarded;
            state.pending_discard = None;
        }
        if cleanup && (state.journal_present || path.exists()) {
            remove_if_exists(&path)?;
            state.journal_present = false;
        }
        Ok(intent)
    }
}

pub(super) fn remove_if_exists(path: &Path) -> RecoveryResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RecoveryError::Io(error)),
    }
}
