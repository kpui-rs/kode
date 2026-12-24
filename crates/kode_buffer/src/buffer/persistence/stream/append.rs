// @author kongweiguang
#![deny(unsafe_code)]

//! Exclusive WAL append execution and checkpoint-phase error mapping.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use crate::buffer::piece_table::PieceTable;
use crate::{DocumentRevision, Edit};

use super::super::journal;
use super::super::worker::WalOperationId;
use super::{RecoveryError, RecoveryResult, RecoveryStream};

impl RecoveryStream {
    /// Verifies a retained task identity before entering the FIFO append path.
    pub(crate) fn append_transaction_operation(
        &self,
        operation: WalOperationId,
        edits: &[Edit],
        current: &PieceTable,
    ) -> RecoveryResult<PathBuf> {
        if operation.recovery_id != self.recovery_id() {
            return Err(RecoveryError::IdentityMismatch);
        }
        self.append_transaction(operation.revision, edits, current)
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
        self.reconcile_manifest_if_unresolved(&mut state)?;
        if state.discarded || state.manifest.discard().is_some() {
            return Err(RecoveryError::Discarded);
        }
        let path = self.paths.journal_path(state.manifest.active_generation());
        if !state.journal_present && revision.raw() <= state.manifest.saved_rev().raw() {
            return Err(RecoveryError::InvalidState(
                "a new generation cannot replay an already saved revision".to_string(),
            ));
        }
        let mut cache = self.append_cache.lock().map_err(|_| {
            RecoveryError::InvalidState("recovery append cache is poisoned".to_string())
        })?;
        let written = match journal::append_wal_file_at_baseline(
            &path,
            state.manifest.baseline(),
            state.manifest.saved_rev(),
            revision,
            edits,
            current,
            &mut cache,
            self.take_append_sync_failure(),
            self.compaction_threshold(),
        ) {
            Ok(written) => written,
            Err(error) if is_checkpoint_degraded(&error) => {
                *cache = None;
                state.journal_present = true;
                self.checkpoint_degraded.store(true, Ordering::Release);
                let phase = journal::checkpoint_phase(&error)
                    .unwrap_or(journal::CheckpointPhase::BeforeReplace);
                return Err(RecoveryError::CheckpointDegraded(phase));
            }
            Err(error) => {
                *cache = None;
                let mapped = journal::recovery_error(&path, error);
                if matches!(mapped, RecoveryError::DurabilityUncertain) {
                    state.journal_present = true;
                }
                return Err(mapped);
            }
        };
        state.journal_present = true;
        self.checkpoint_degraded.store(false, Ordering::Release);
        Ok(written)
    }
}

fn is_checkpoint_degraded(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|source| source.downcast_ref::<journal::CheckpointDegradedError>())
        .is_some()
}
