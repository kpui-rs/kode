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
                    self.recovery_worker = Some(worker);
                    return Err(queue_to_buffer(&error));
                }
            }
        }
        if !stream.is_discarded() {
            match stream.discard() {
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
}
