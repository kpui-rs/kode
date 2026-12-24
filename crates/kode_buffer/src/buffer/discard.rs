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
    /// Preserves the buffer's current content, revision, history state, and dirty flag. Always opens
    /// and durably publishes a fresh successor lineage before retiring this buffer's own
    /// predecessor stream so failures leave the predecessor recoverable and success leaves one.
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
        // Snapshot the predecessor and publish the successor before touching the old stream so
        // any creation or checkpoint failure leaves the predecessor intact and recoverable.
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
        self.recovery_stream = Some(new_stream);
        self.recovery_worker = Some(worker);
        // Retire only this buffer's own predecessor after the successor is durably published so
        // crash recovery sees one lineage and a later discard cannot resurrect old edits.
        if let Some(prev) = old_stream
            && !prev.is_discarded()
        {
            match prev.discard() {
                Ok(_) | Err(RecoveryError::Discarded) => {}
                Err(error) => return Err(recovery_to_buffer(error)),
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
mod tests {
    use std::fmt::Display;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::buffer::persistence::{RecoveryId, RecoveryStream, RecoveryWorker};
    use crate::{ByteOffset, DocumentId, TextBuffer};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn ok<T, E: Display>(res: Result<T, E>, ctx: &str) -> T {
        res.unwrap_or_else(|e| panic!("{ctx}: {e}"))
    }

    fn temp_file(label: &str) -> (PathBuf, PathBuf) {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-discard-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        ok(fs::create_dir_all(&dir), "mkdir failed");
        let file = dir.join("doc.txt");
        ok(fs::write(&file, b"saved-baseline"), "write failed");
        (dir, file)
    }

    fn dirty_with_dead_worker(
        label: &str,
        id: DocumentId,
    ) -> (PathBuf, PathBuf, TextBuffer, PathBuf, Arc<RecoveryWorker>) {
        let (dir, file) = temp_file(label);
        let mut buffer = ok(TextBuffer::open_with_id(&file, id), "open failed");
        ok(
            buffer.apply_edit(ByteOffset(0), ByteOffset(5), "draft"),
            "edit failed",
        );
        ok(buffer.flush_recovery(), "flush failed");
        let old_wal = ok(buffer.recovery_path(), "path failed")
            .unwrap_or_else(|| panic!("expected original WAL"));
        let dead_worker = buffer
            .recovery_worker
            .as_ref()
            .cloned()
            .unwrap_or_else(|| panic!("expected worker"));
        ok(
            dead_worker.shutdown(super::DISCARD_WORKER_SHUTDOWN_TIMEOUT),
            "shutdown failed",
        );
        assert!(!dead_worker.is_accepting());
        (dir, file, buffer, old_wal, dead_worker)
    }

    #[test]
    fn discard_recovery_writes_barrier_and_prevents_resurrection() {
        let (dir, file) = temp_file("barrier");
        let id = DocumentId::new(88_001);
        let mut buffer = ok(TextBuffer::open_with_id(&file, id), "open failed");
        ok(
            buffer.apply_edit(ByteOffset(0), ByteOffset(5), "unsaved"),
            "edit failed",
        );
        ok(buffer.flush_recovery(), "flush failed");
        let wal =
            ok(buffer.recovery_path(), "path failed").unwrap_or_else(|| panic!("expected WAL"));
        assert!(wal.exists());
        ok(buffer.discard_recovery(), "discard failed");
        // Repeating discard on an already-discarded stream must remain idempotent.
        ok(buffer.discard_recovery(), "second discard failed");
        assert!(!wal.exists());
        drop(buffer);
        let reopened = ok(TextBuffer::open_recovering(&file, id), "reopen failed");
        assert_eq!(ok(reopened.read_text(), "read"), "saved-baseline");
        assert!(!reopened.is_dirty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn discard_recovery_on_untitled_buffer_is_noop() {
        let mut buffer = ok(TextBuffer::new("scratch"), "new");
        ok(buffer.apply_edit(ByteOffset(7), ByteOffset(7), "!"), "edit");
        ok(buffer.discard_recovery(), "untitled discard failed");
    }

    #[test]
    fn discard_recovery_leaves_other_instance_stream_intact() {
        let (dir, file) = temp_file("isolated");
        let (id_a, id_b) = (DocumentId::new(88_002), DocumentId::new(88_003));
        let mut buf_a = ok(TextBuffer::open_with_id(&file, id_a), "open A");
        ok(
            buf_a.apply_edit(ByteOffset(0), ByteOffset(5), "alpha"),
            "edit A",
        );
        ok(buf_a.flush_recovery(), "flush A");
        let wal_a = ok(buf_a.recovery_path(), "path A").unwrap_or_else(|| panic!("expected WAL A"));
        let mut buf_b = ok(TextBuffer::open_with_id(&file, id_b), "open B");
        ok(
            buf_b.apply_edit(ByteOffset(0), ByteOffset(5), "bravo"),
            "edit B",
        );
        ok(buf_b.flush_recovery(), "flush B");
        drop(buf_a);
        ok(buf_b.discard_recovery(), "discard B failed");
        assert!(wal_a.exists());
        let recovered_a = ok(TextBuffer::open_recovering(&file, id_a), "recover A failed");
        assert_eq!(ok(recovered_a.read_text(), "read A"), "alpha-baseline");
        drop(buf_b);
        drop(recovered_a);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_recovery_after_aborted_discard_keeps_dirty_state_and_save_live() {
        let (dir, file) = temp_file("restore");
        let id = DocumentId::new(88_004);
        let mut buffer = ok(TextBuffer::open_with_id(&file, id), "open failed");
        ok(
            buffer.apply_edit(ByteOffset(0), ByteOffset(5), "draft"),
            "edit",
        );
        ok(buffer.flush_recovery(), "flush failed");
        ok(buffer.discard_recovery(), "discard failed");
        ok(buffer.restore_recovery_after_aborted_discard(), "restore");
        assert!(buffer.is_dirty());
        let wal = ok(buffer.recovery_path(), "path").unwrap_or_else(|| panic!("expected WAL"));
        assert!(wal.exists());
        ok(
            buffer.apply_edit(ByteOffset(5), ByteOffset(5), "!"),
            "post-restore edit",
        );
        ok(buffer.save(), "post-restore save failed");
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
        let (dir, file) = temp_file("retry-manifest");
        let stream = ok(
            RecoveryStream::open_with_root(
                &dir.join("recovery"),
                &file,
                DocumentId::new(88_005),
                RecoveryId::from_bytes([7; 16]),
            ),
            "stream open failed",
        );
        stream.fail_next_manifest_dir_sync();
        assert!(stream.discard().is_err());
        ok(stream.discard(), "discard retry failed");
        assert!(stream.is_discarded());
        assert!(!stream.has_pending_journal_cleanup());
        assert!(!stream.journal_path().exists());
        drop(stream);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn discard_retry_does_not_mark_discarded_before_manifest_publish() {
        let (dir, file) = temp_file("retry-reread");
        let stream = ok(
            RecoveryStream::open_with_root(
                &dir.join("recovery"),
                &file,
                DocumentId::new(88_006),
                RecoveryId::from_bytes([9; 16]),
            ),
            "stream open failed",
        );
        stream.fail_next_manifest_reread();
        assert!(stream.discard().is_err());
        assert!(!stream.is_discarded());
        assert!(stream.journal_path().exists());
        ok(stream.discard(), "retry after reread failure failed");
        assert!(stream.is_discarded());
        assert!(!stream.journal_path().exists());
        drop(stream);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_after_partial_discard_with_stopped_worker_and_retained_wal_recovers() {
        let (dir, file) = temp_file("partial-discard-restore");
        let id = DocumentId::new(88_007);
        let mut buffer = ok(TextBuffer::open_with_id(&file, id), "open failed");
        ok(
            buffer.apply_edit(ByteOffset(0), ByteOffset(5), "draft"),
            "edit",
        );
        ok(buffer.flush_recovery(), "flush failed");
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
        ok(old_stream.persist_discard_intent(), "persist discard");
        assert!(buffer.recovery_worker.is_none());
        assert!(old_stream.has_durable_discard_intent());
        assert!(old_stream.journal_path().exists());
        ok(buffer.restore_recovery_after_aborted_discard(), "restore");
        assert!(buffer.recovery_worker.is_some());
        assert!(buffer.is_dirty());
        ok(
            buffer.apply_edit(ByteOffset(5), ByteOffset(5), "ed"),
            "post-restore edit",
        );
        ok(buffer.flush_recovery(), "post-restore flush failed");
        let restored_wal =
            ok(buffer.recovery_path(), "wal path").unwrap_or_else(|| panic!("expected WAL"));
        assert!(restored_wal.exists());
        assert_ne!(restored_wal, old_stream.journal_path());
        drop(old_stream);
        drop(buffer);
        let mut recovered = ok(TextBuffer::open_recovering(&file, id), "recover failed");
        assert!(recovered.is_dirty());
        assert_eq!(ok(recovered.read_text(), "read"), "drafted-baseline");
        ok(recovered.save(), "save recovered failed");
        assert_eq!(
            fs::read_to_string(&file).unwrap_or_default(),
            "drafted-baseline"
        );
        drop(recovered);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_replaces_dead_worker_so_edit_flush_and_save_succeed() {
        let id = DocumentId::new(88_008);
        let (dir, file, mut buffer, old_wal, dead_worker) =
            dirty_with_dead_worker("dead-worker-restore", id);
        assert!(
            buffer
                .apply_edit(ByteOffset(5), ByteOffset(5), "x")
                .is_err()
        );
        ok(buffer.restore_recovery_after_aborted_discard(), "restore");
        assert!(
            buffer
                .recovery_worker
                .as_ref()
                .is_some_and(|w| w.is_accepting())
        );
        assert!(!old_wal.exists(), "retired predecessor WAL must be removed");
        assert!(buffer.is_dirty());
        ok(
            buffer.apply_edit(ByteOffset(5), ByteOffset(5), "ed"),
            "post-restore edit",
        );
        ok(buffer.flush_recovery(), "post-restore flush failed");
        let restored_wal =
            ok(buffer.recovery_path(), "wal path").unwrap_or_else(|| panic!("expected WAL"));
        assert!(restored_wal.exists());
        assert_ne!(restored_wal, old_wal);
        ok(buffer.save(), "post-restore save failed");
        assert!(!buffer.is_dirty());
        assert_eq!(
            fs::read_to_string(&file).unwrap_or_default(),
            "drafted-baseline"
        );
        drop(dead_worker);
        drop(buffer);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_after_dead_worker_edit_and_drop_recovers_newest_edits() {
        let id = DocumentId::new(88_009);
        let (dir, file, mut buffer, old_wal, dead_worker) =
            dirty_with_dead_worker("dead-worker-crash", id);
        ok(buffer.restore_recovery_after_aborted_discard(), "restore");
        assert!(!old_wal.exists());
        ok(
            buffer.apply_edit(ByteOffset(5), ByteOffset(5), "ed"),
            "post-restore edit",
        );
        ok(buffer.flush_recovery(), "post-restore flush failed");
        drop(dead_worker);
        drop(buffer);
        let recovered = ok(
            TextBuffer::open_recovering(&file, id),
            "crash recovery must select successor lineage, not RecoveryRequired",
        );
        assert!(recovered.is_dirty());
        assert_eq!(ok(recovered.read_text(), "read"), "drafted-baseline");
        drop(recovered);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_after_dead_worker_then_discard_prevents_old_lineage_resurrection() {
        let id = DocumentId::new(88_010);
        let (dir, file, mut buffer, old_wal, dead_worker) =
            dirty_with_dead_worker("dead-worker-discard", id);
        ok(buffer.restore_recovery_after_aborted_discard(), "restore");
        assert!(!old_wal.exists());
        ok(buffer.discard_recovery(), "discard after restore failed");
        drop(dead_worker);
        drop(buffer);
        let reopened = ok(TextBuffer::open_recovering(&file, id), "reopen failed");
        assert!(!reopened.is_dirty());
        assert_eq!(ok(reopened.read_text(), "read"), "saved-baseline");
        drop(reopened);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_failure_during_successor_publication_leaves_predecessor_recoverable() {
        let id = DocumentId::new(88_011);
        let (dir, file, mut buffer, old_wal, dead_worker) =
            dirty_with_dead_worker("dead-worker-fail", id);
        let old_stream = buffer
            .recovery_stream
            .as_ref()
            .cloned()
            .unwrap_or_else(|| panic!("expected predecessor stream"));
        // Force `open_fresh_with_savepoint` to fail with `BaselineMismatch`.
        buffer.external_fingerprint = None;
        assert!(buffer.restore_recovery_after_aborted_discard().is_err());
        assert!(old_wal.exists(), "predecessor WAL must stay intact");
        assert!(!old_stream.is_discarded());
        assert_eq!(
            buffer.recovery_stream.as_ref().map(|s| s.recovery_id()),
            Some(old_stream.recovery_id())
        );
        drop(old_stream);
        drop(dead_worker);
        drop(buffer);
        let recovered = ok(
            TextBuffer::open_recovering(&file, id),
            "predecessor must remain recoverable after failed restore",
        );
        assert!(recovered.is_dirty());
        assert_eq!(ok(recovered.read_text(), "read"), "draft-baseline");
        drop(recovered);
        let _ = fs::remove_dir_all(dir);
    }
}
