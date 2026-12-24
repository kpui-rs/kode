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
        self.clear_discarded_flags();
        Ok(())
    }

    /// Re-initializes live crash recovery from the in-memory document after an aborted multi-file discard.
    ///
    /// Preserves the buffer's current content, revision, history state, and dirty flag. When the
    /// prior stream has a durable discard intent (in manifest or WAL) or failed WAL cleanup, opens
    /// a fresh exclusive recovery lineage and persists a full checkpoint if unsaved edits exist.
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
        // Open a fresh recovery lineage whenever the prior worker is missing or stopped so
        // any detached thread or outstanding WAL data cannot race with the live replacement.
        let open_fresh_stream = needs_fresh_stream || worker_dead;
        if let Some(worker) = self.recovery_worker.take()
            && worker.is_accepting()
        {
            let _ = worker.shutdown(DISCARD_WORKER_SHUTDOWN_TIMEOUT);
        }
        let stream = if open_fresh_stream {
            let saved_state = self.saved_state.unwrap_or(self.current_state);
            std::sync::Arc::new(
                crate::buffer::persistence::RecoveryStream::open_fresh_with_savepoint(
                    &path,
                    self.id,
                    self.saved_revision,
                    saved_state,
                    self.external_fingerprint,
                )
                .map_err(recovery_to_buffer)?,
            )
        } else if let Some(existing) = self.recovery_stream.as_ref().cloned() {
            existing
        } else {
            return Ok(());
        };
        let needs_checkpoint = if open_fresh_stream {
            self.revision.raw() > self.saved_revision.raw()
        } else {
            self.revision.raw() > self.durable_revision.raw()
        };
        if needs_checkpoint {
            stream
                .persist_checkpoint(self.revision, &self.table)
                .map_err(recovery_to_buffer)?;
        }
        let worker = std::sync::Arc::new(crate::buffer::persistence::RecoveryWorker::new());
        let durable = if self.revision.raw() > self.saved_revision.raw() {
            self.revision
        } else {
            self.saved_revision
        };
        worker.seed_durable(durable);
        self.durable_revision = durable;
        self.recovery_stream = Some(stream);
        self.recovery_worker = Some(worker);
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
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::{ByteOffset, DocumentId, TextBuffer};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_file(label: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-discard-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let file = dir.join("doc.txt");
        fs::write(&file, b"saved-baseline").unwrap_or_else(|e| panic!("write failed: {e}"));
        (dir, file)
    }

    #[test]
    fn discard_recovery_writes_barrier_and_prevents_resurrection() {
        let (dir, file) = temp_file("barrier");
        let id = DocumentId::new(88_001);
        let mut buffer =
            TextBuffer::open_with_id(&file, id).unwrap_or_else(|e| panic!("open failed: {e}"));
        buffer
            .apply_edit(ByteOffset(0), ByteOffset(5), "unsaved")
            .unwrap_or_else(|e| panic!("edit failed: {e}"));
        buffer
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush failed: {e}"));
        let wal = buffer
            .recovery_path()
            .unwrap_or_else(|e| panic!("path failed: {e}"))
            .unwrap_or_else(|| panic!("expected WAL file"));
        assert!(wal.exists());

        buffer
            .discard_recovery()
            .unwrap_or_else(|e| panic!("discard failed: {e}"));
        // Repeating discard on an already-discarded stream must remain idempotent.
        buffer
            .discard_recovery()
            .unwrap_or_else(|e| panic!("second discard failed: {e}"));
        assert!(!wal.exists());
        drop(buffer);

        let reopened =
            TextBuffer::open_recovering(&file, id).unwrap_or_else(|e| panic!("reopen failed: {e}"));
        assert_eq!(
            reopened.read_text().unwrap_or_else(|e| panic!("read: {e}")),
            "saved-baseline"
        );
        assert!(!reopened.is_dirty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn discard_recovery_on_untitled_buffer_is_noop() {
        let mut buffer = TextBuffer::new("scratch").unwrap_or_else(|e| panic!("{e}"));
        buffer
            .apply_edit(ByteOffset(7), ByteOffset(7), "!")
            .unwrap_or_else(|e| panic!("{e}"));
        buffer
            .discard_recovery()
            .unwrap_or_else(|e| panic!("untitled discard failed: {e}"));
    }

    #[test]
    fn discard_recovery_leaves_other_instance_stream_intact() {
        let (dir, file) = temp_file("isolated");
        let id_a = DocumentId::new(88_002);
        let id_b = DocumentId::new(88_003);
        let mut buf_a =
            TextBuffer::open_with_id(&file, id_a).unwrap_or_else(|e| panic!("open A: {e}"));
        buf_a
            .apply_edit(ByteOffset(0), ByteOffset(5), "alpha")
            .unwrap_or_else(|e| panic!("edit A: {e}"));
        buf_a
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush A: {e}"));
        let wal_a = buf_a
            .recovery_path()
            .unwrap_or_else(|e| panic!("path A: {e}"))
            .unwrap_or_else(|| panic!("expected WAL A"));

        let mut buf_b =
            TextBuffer::open_with_id(&file, id_b).unwrap_or_else(|e| panic!("open B: {e}"));
        buf_b
            .apply_edit(ByteOffset(0), ByteOffset(5), "bravo")
            .unwrap_or_else(|e| panic!("edit B: {e}"));
        buf_b
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush B: {e}"));
        drop(buf_a);

        buf_b
            .discard_recovery()
            .unwrap_or_else(|e| panic!("discard B failed: {e}"));
        assert!(wal_a.exists());
        let recovered_a = TextBuffer::open_recovering(&file, id_a)
            .unwrap_or_else(|e| panic!("recover A failed: {e}"));
        assert_eq!(
            recovered_a
                .read_text()
                .unwrap_or_else(|e| panic!("read A: {e}")),
            "alpha-baseline"
        );
        drop(buf_b);
        drop(recovered_a);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_recovery_after_aborted_discard_keeps_dirty_state_and_save_live() {
        let (dir, file) = temp_file("restore");
        let id = DocumentId::new(88_004);
        let mut buffer =
            TextBuffer::open_with_id(&file, id).unwrap_or_else(|e| panic!("open failed: {e}"));
        buffer
            .apply_edit(ByteOffset(0), ByteOffset(5), "draft")
            .unwrap_or_else(|e| panic!("edit failed: {e}"));
        buffer
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush failed: {e}"));
        buffer
            .discard_recovery()
            .unwrap_or_else(|e| panic!("discard failed: {e}"));

        buffer
            .restore_recovery_after_aborted_discard()
            .unwrap_or_else(|e| panic!("restore failed: {e}"));
        assert!(buffer.is_dirty());
        let wal = buffer
            .recovery_path()
            .unwrap_or_else(|e| panic!("path failed: {e}"))
            .unwrap_or_else(|| panic!("expected restored WAL"));
        assert!(wal.exists());

        // Subsequent edits and save() must succeed on the restored live stream.
        buffer
            .apply_edit(ByteOffset(5), ByteOffset(5), "!")
            .unwrap_or_else(|e| panic!("post-restore edit failed: {e}"));
        buffer
            .save()
            .unwrap_or_else(|e| panic!("post-restore save failed: {e}"));
        assert!(!buffer.is_dirty());
        assert_eq!(
            fs::read_to_string(&file).unwrap_or_default(),
            "draft!-baseline"
        );
        drop(buffer);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn discard_retry_finishes_cleanup_after_manifest_publish_failure() {
        use crate::buffer::persistence::{RecoveryId, RecoveryStream};

        let (dir, file) = temp_file("retry-manifest");
        let recovery_root = dir.join("recovery");
        let id = DocumentId::new(88_005);
        let stream = RecoveryStream::open_with_root(
            &recovery_root,
            &file,
            id,
            RecoveryId::from_bytes([7; 16]),
        )
        .unwrap_or_else(|e| panic!("stream open failed: {e}"));
        stream.fail_next_manifest_dir_sync();
        assert!(stream.discard().is_err());
        // Retry must finish any remaining manifest publication and WAL removal idempotently.
        stream
            .discard()
            .unwrap_or_else(|e| panic!("discard retry failed: {e}"));
        assert!(stream.is_discarded());
        assert!(!stream.has_pending_journal_cleanup());
        assert!(!stream.journal_path().exists());
        drop(stream);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn discard_retry_does_not_mark_discarded_before_manifest_publish() {
        use crate::buffer::persistence::{RecoveryId, RecoveryStream};

        let (dir, file) = temp_file("retry-reread");
        let recovery_root = dir.join("recovery");
        let id = DocumentId::new(88_006);
        let stream = RecoveryStream::open_with_root(
            &recovery_root,
            &file,
            id,
            RecoveryId::from_bytes([9; 16]),
        )
        .unwrap_or_else(|e| panic!("stream open failed: {e}"));
        stream.fail_next_manifest_reread();
        assert!(stream.discard().is_err());
        assert!(!stream.is_discarded());
        assert!(stream.journal_path().exists());
        stream
            .discard()
            .unwrap_or_else(|e| panic!("retry after reread failure failed: {e}"));
        assert!(stream.is_discarded());
        assert!(!stream.journal_path().exists());
        drop(stream);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_after_partial_discard_with_stopped_worker_and_retained_wal_recovers() {
        let (dir, file) = temp_file("partial-discard-restore");
        let id = DocumentId::new(88_007);
        let mut buffer =
            TextBuffer::open_with_id(&file, id).unwrap_or_else(|e| panic!("open failed: {e}"));
        buffer
            .apply_edit(ByteOffset(0), ByteOffset(5), "draft")
            .unwrap_or_else(|e| panic!("edit failed: {e}"));
        buffer
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush failed: {e}"));

        // Simulate a discard that stopped the worker and persisted the discard intent/manifest
        // while WAL cleanup could not remove the old journal file.
        if let Some(worker) = buffer.recovery_worker.take() {
            let _ = worker.shutdown(super::DISCARD_WORKER_SHUTDOWN_TIMEOUT);
        }
        let old_stream = buffer
            .recovery_stream
            .as_ref()
            .cloned()
            .unwrap_or_else(|| panic!("expected recovery stream"));
        old_stream
            .persist_discard_intent()
            .unwrap_or_else(|e| panic!("persist discard intent failed: {e}"));
        assert!(buffer.recovery_worker.is_none());
        assert!(old_stream.has_durable_discard_intent());
        assert!(old_stream.journal_path().exists());

        buffer
            .restore_recovery_after_aborted_discard()
            .unwrap_or_else(|e| panic!("restore failed: {e}"));
        assert!(buffer.recovery_worker.is_some());
        assert!(buffer.is_dirty());
        buffer
            .apply_edit(ByteOffset(5), ByteOffset(5), "ed")
            .unwrap_or_else(|e| panic!("post-restore edit failed: {e}"));
        buffer
            .flush_recovery()
            .unwrap_or_else(|e| panic!("post-restore flush failed: {e}"));
        let restored_wal = buffer
            .recovery_path()
            .unwrap_or_else(|e| panic!("wal path failed: {e}"))
            .unwrap_or_else(|| panic!("expected restored WAL"));
        assert!(restored_wal.exists());
        assert_ne!(restored_wal, old_stream.journal_path());
        drop(old_stream);
        drop(buffer);

        // Crash recovery must find only the restored lineage with post-restore edits.
        let mut recovered = TextBuffer::open_recovering(&file, id)
            .unwrap_or_else(|e| panic!("recover failed: {e}"));
        assert!(recovered.is_dirty());
        assert_eq!(
            recovered
                .read_text()
                .unwrap_or_else(|e| panic!("read: {e}")),
            "drafted-baseline"
        );
        recovered
            .save()
            .unwrap_or_else(|e| panic!("save recovered failed: {e}"));
        assert_eq!(
            fs::read_to_string(&file).unwrap_or_default(),
            "drafted-baseline"
        );
        drop(recovered);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_replaces_dead_worker_so_edit_flush_and_save_succeed() {
        let (dir, file) = temp_file("dead-worker-restore");
        let id = DocumentId::new(88_008);
        let mut buffer =
            TextBuffer::open_with_id(&file, id).unwrap_or_else(|e| panic!("open failed: {e}"));
        buffer
            .apply_edit(ByteOffset(0), ByteOffset(5), "draft")
            .unwrap_or_else(|e| panic!("edit failed: {e}"));
        buffer
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush failed: {e}"));
        let old_wal = buffer
            .recovery_path()
            .unwrap_or_else(|e| panic!("path failed: {e}"))
            .unwrap_or_else(|| panic!("expected original WAL"));

        // Simulate a timed-out/shut-down worker still attached to the dirty buffer.
        let dead_worker = buffer
            .recovery_worker
            .as_ref()
            .cloned()
            .unwrap_or_else(|| panic!("expected worker"));
        dead_worker
            .shutdown(super::DISCARD_WORKER_SHUTDOWN_TIMEOUT)
            .unwrap_or_else(|e| panic!("shutdown failed: {e}"));
        assert!(!dead_worker.is_accepting());
        assert!(
            buffer
                .apply_edit(ByteOffset(5), ByteOffset(5), "x")
                .is_err()
        );

        buffer
            .restore_recovery_after_aborted_discard()
            .unwrap_or_else(|e| panic!("restore failed: {e}"));
        assert!(
            buffer
                .recovery_worker
                .as_ref()
                .is_some_and(|worker| worker.is_accepting())
        );
        assert!(old_wal.exists(), "original WAL must not be dropped");
        assert!(buffer.is_dirty());
        buffer
            .apply_edit(ByteOffset(5), ByteOffset(5), "ed")
            .unwrap_or_else(|e| panic!("post-restore edit failed: {e}"));
        buffer
            .flush_recovery()
            .unwrap_or_else(|e| panic!("post-restore flush failed: {e}"));
        buffer
            .save()
            .unwrap_or_else(|e| panic!("post-restore save failed: {e}"));
        assert!(!buffer.is_dirty());
        assert_eq!(
            fs::read_to_string(&file).unwrap_or_default(),
            "drafted-baseline"
        );
        drop(dead_worker);
        drop(buffer);
        let _ = fs::remove_dir_all(dir);
    }
}
