// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit discard barrier executed on the buffer's own live recovery stream.

use std::time::Duration;

use crate::BufferIoResult;
use crate::buffer::TextBuffer;
use crate::buffer::persistence::{
    RecoveryError, RecoveryQueueError, queue_to_buffer, recovery_to_buffer,
};

const DISCARD_WORKER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

impl TextBuffer {
    /// Persists a durable discard barrier on this buffer's own live recovery stream.
    ///
    /// Stops the owned recovery worker while retaining the exclusive `StreamLock`, writes the
    /// manifest and WAL discard tombstone, and removes only this stream's active generation file.
    /// Never releases locks early or sweeps recovery journals owned by other instances.
    pub fn discard_recovery(&mut self) -> BufferIoResult<()> {
        let Some(stream) = self.recovery_stream.as_ref().cloned() else {
            self.clear_discarded_flags();
            return Ok(());
        };
        if let Some(worker) = self.recovery_worker.take() {
            match worker.shutdown(DISCARD_WORKER_SHUTDOWN_TIMEOUT) {
                Ok(()) | Err(RecoveryQueueError::CheckpointDegraded) => {}
                Err(error) => {
                    // Flag degraded state while keeping the stopped worker attached until
                    // rollback/restore explicitly detaches it and opens a live replacement.
                    self.checkpoint_degraded = true;
                    self.recovery_worker = Some(worker);
                    return Err(queue_to_buffer(&error));
                }
            }
        }
        if !stream.is_discarded() || stream.has_pending_journal_cleanup() {
            match stream.discard() {
                Ok(_) | Err(RecoveryError::Discarded) => {}
                Err(error) => return Err(recovery_to_buffer(error)),
            }
        }
        stream.retry_retired_streams().map_err(recovery_to_buffer)?;
        self.clear_discarded_flags();
        Ok(())
    }

    /// Re-initializes live crash recovery from the in-memory document after an aborted multi-file discard.
    ///
    /// Preserves the buffer's current content, revision, history state, and dirty flag. Always opens
    /// a fresh successor, durably checkpoints dirty content, records the supersession link, and
    /// only then installs the successor and retires this buffer's own predecessor stream.
    pub fn restore_recovery_after_aborted_discard(&mut self) -> BufferIoResult<()> {
        let Some(path) = self.metadata.path.clone() else {
            return Ok(());
        };
        let worker_dead = self
            .recovery_worker
            .as_ref()
            .is_none_or(|worker| !worker.is_accepting());
        let needs_fresh_stream = self
            .recovery_stream
            .as_ref()
            .is_none_or(|stream| stream.has_durable_discard_intent());
        if !needs_fresh_stream && !worker_dead {
            return Ok(());
        }
        // Step 1: Open the successor and persist its full checkpoint before touching the old
        // stream so any failure leaves the predecessor intact and recoverable.
        let old_stream = self.recovery_stream.clone();
        let saved_state = self.saved_state.unwrap_or(self.current_state);
        let new_stream = std::sync::Arc::new(
            crate::buffer::persistence::RecoveryStream::open_fresh_with_savepoint(
                &path,
                self.id,
                self.saved_revision,
                saved_state,
                self.external_fingerprint,
            )
            .map_err(recovery_to_buffer)?,
        );
        let needs_checkpoint = self.revision.raw() > self.saved_revision.raw();
        if needs_checkpoint {
            new_stream
                .persist_checkpoint(self.revision, &self.table)
                .map_err(recovery_to_buffer)?;
        }
        // Step 2: Durably record the supersession link before swapping or retiring the
        // predecessor so crashes before discard never cause ambiguity or resurrection.
        if let Some(prev) = old_stream.as_ref()
            && !prev.is_discarded()
            && needs_checkpoint
        {
            new_stream
                .record_supersedes(prev.recovery_id())
                .map_err(recovery_to_buffer)?;
        }
        // Step 3: Install the successor and live worker, transfer deferred retirements, and
        // retire the predecessor; retain it for retry if its discard fails.
        if let Some(worker) = self.recovery_worker.take()
            && worker.is_accepting()
        {
            let _ = worker.shutdown(DISCARD_WORKER_SHUTDOWN_TIMEOUT);
        }
        let worker = std::sync::Arc::new(crate::buffer::persistence::RecoveryWorker::new());
        let durable = if needs_checkpoint {
            self.revision
        } else {
            self.saved_revision
        };
        worker.seed_durable(durable);
        self.durable_revision = durable;
        let installed = std::sync::Arc::clone(&new_stream);
        self.recovery_stream = Some(new_stream);
        self.recovery_worker = Some(worker);
        if let Some(prev) = old_stream {
            for deferred in prev.take_retired_streams() {
                if !deferred.is_discarded() || deferred.has_pending_journal_cleanup() {
                    match deferred.discard() {
                        Ok(_) | Err(RecoveryError::Discarded) => {}
                        Err(_) => installed.retain_retired_stream(deferred),
                    }
                }
            }
            if !prev.is_discarded() {
                match prev.discard() {
                    Ok(_) | Err(RecoveryError::Discarded) => {}
                    Err(error) => {
                        installed.retain_retired_stream(prev);
                        return Err(recovery_to_buffer(error));
                    }
                }
            }
        }
        self.clear_discarded_flags();
        Ok(())
    }

    /// Clears transient recovery/save state after a discard barrier is durable or absent.
    fn clear_discarded_flags(&mut self) {
        self.pending_streaming_retry = None;
        self.checkpoint_degraded = false;
        self.save_operation = None;
        self.pending_completion = None;
    }
}

#[cfg(test)]
mod supersession_tests;
#[cfg(test)]
mod tests;
