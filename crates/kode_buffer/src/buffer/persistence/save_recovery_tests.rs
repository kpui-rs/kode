// @author kongweiguang
#![deny(unsafe_code)]

//! Buffer-level J09/J10, J12/J13, and B3/B4 integration regression tests.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    BufferError, ByteOffset, DocumentId, SaveFaultPoint, SaveFaults, SaveOutcome, TextBuffer,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-b02-save-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("{error}"));
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn j09_buffer_crash_before_manifest_rotation_recovers_concurrent_edit() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(8_301);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "c"));
    let completion = session.publish(&SaveFaults::at(SaveFaultPoint::BeforeManifestRotation));
    let outcome = ok(buffer.complete_save(completion));
    assert!(matches!(outcome, SaveOutcome::RecoveryRequired { .. }));
    drop(buffer);
    let recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "c");
    assert_eq!(recovered.revision().raw(), 2);
}

#[test]
fn j10_buffer_crash_after_rotation_recovers_and_preserves_active_file() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(8_310);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "c"));
    let completion = session.publish(&SaveFaults::at(
        SaveFaultPoint::AfterManifestRotationBeforeCleanup,
    ));
    let outcome = ok(buffer.complete_save(completion));
    assert!(matches!(outcome, SaveOutcome::CommittedRemapPending { .. }));
    drop(buffer);
    let recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "c");
    assert_eq!(recovered.revision().raw(), 2);
    let active = ok(recovered.recovery_path()).unwrap_or_else(|| panic!("missing WAL"));
    let recovery_directory = active.parent().map(PathBuf::from).unwrap_or_default();
    drop(recovered);
    let _cleanup = ok(super::cleanup_stale_directory(&recovery_directory));
    assert!(active.exists());
}

#[test]
fn j13_queue_full_rejects_edit_without_reverting_accepted_work() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open_with_id(&path, DocumentId::new(8_320)));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    ok(buffer.flush_recovery());
    let accepted = buffer.accepted_revision();
    let before = ok(buffer.read_text());
    let huge = "x".repeat(4 * 1024 * 1024);
    let result = buffer.apply_edit(ByteOffset(0), ByteOffset(0), &huge);
    assert_eq!(result, Err(BufferError::QueueFull));
    assert_eq!(buffer.accepted_revision(), accepted);
    assert_eq!(ok(buffer.read_text()), before);
    assert!(buffer.accepted_revision() >= buffer.queued_revision());
    assert!(buffer.queued_revision() >= buffer.durable_revision());
    assert!(!buffer.checkpoint_degraded());
}

#[test]
fn b4_reconcile_pins_session_history_state_with_concurrent_edit() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open_with_id(&path, DocumentId::new(8_330)));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    let pinned = session.history_state_id();
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "c"));
    let completion = session.publish(&SaveFaults::default());
    let outcome = ok(buffer.complete_save(completion));
    assert!(matches!(outcome, SaveOutcome::Committed { .. }));
    assert_eq!(buffer.saved_history_state_id(), Some(pinned));
    assert!(buffer.is_dirty());
    assert!(buffer.accepted_revision() >= buffer.queued_revision());
    assert!(buffer.queued_revision() >= buffer.durable_revision());
}

#[test]
fn retry_rechecks_digest_before_cleanup() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open_with_id(&path, DocumentId::new(8_340)));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    let completion = session.publish(&SaveFaults::at(SaveFaultPoint::AfterReplaceBeforeRemap));
    let outcome = ok(buffer.complete_save(completion));
    assert!(matches!(outcome, SaveOutcome::CommittedRemapPending { .. }));
    let journal = ok(buffer.recovery_path()).unwrap_or_else(|| panic!("missing WAL"));
    ok(fs::write(&path, b"evil"));
    assert!(buffer.retry_remap().is_err());
    assert!(journal.exists());
    assert_eq!(ok(buffer.read_text()), "b");
}

#[test]
fn b3_buffer_snapshot_never_clobbers_existing_destination() {
    let directory = TestDir::new();
    let path = directory.file("live.txt");
    ok(fs::write(&path, b"live"));
    let mut buffer = ok(TextBuffer::open_live_read_only(&path));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let destination = path.with_file_name(format!(".{name}.kode-{}.base", buffer.id().raw()));
    ok(fs::write(&destination, b"foreign"));
    let result = buffer.create_editable_snapshot();
    assert_eq!(result, Err(BufferError::ExternalConflict));
    assert_eq!(ok(fs::read(&destination)), b"foreign");
    ok(fs::remove_file(&destination));
    let created = ok(buffer.create_editable_snapshot());
    assert_eq!(created, destination);
    assert_eq!(ok(buffer.read_text()), "live");
}
