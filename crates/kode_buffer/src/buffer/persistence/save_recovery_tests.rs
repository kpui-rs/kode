// @author kongweiguang
#![deny(unsafe_code)]

//! Buffer-level J09/J10, J12/J13, and B3/B4 integration regression tests.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::{
    BufferError, ByteOffset, DocumentId, DocumentRevision, ExternalChange, HistoryStateId,
    LineEnding, RecoveryId, RecoveryManifest, RecoveryStream, SaveFaultPoint, SaveFaults,
    SaveOutcome, TextBuffer, TextEncoding,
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
    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "c");
    assert_eq!(recovered.revision().raw(), 2);
    ok(recovered.apply_edit(ByteOffset(0), ByteOffset(1), "d"));
    ok(recovered.flush_recovery());
    assert!(matches!(
        ok(recovered.save()),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(ok(recovered.read_text()), "d");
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
fn j20_large_paste_streams_and_recovers_as_one_undo_step() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(8_320);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    let huge = "a🦀".repeat(1_000_000);
    let expected = format!("{huge}a");

    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(0), &huge));
    ok(buffer.flush_recovery());
    assert_eq!(buffer.revision().raw(), 1);
    assert_eq!(buffer.durable_revision().raw(), 1);
    assert_eq!(ok(buffer.read_text()), expected);
    let journal = ok(buffer.recovery_path()).unwrap_or_else(|| panic!("missing WAL"));
    assert!(journal.exists());
    drop(buffer);

    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(recovered.revision().raw(), 1);
    assert_eq!(ok(recovered.read_text()), expected);
    assert!(ok(recovered.undo_recovered()));
    assert_eq!(ok(recovered.read_text()), "a");
    assert!(!ok(recovered.undo_recovered()));
}

#[test]
fn j05_wal_directory_sync_failure_is_not_acknowledged_before_retry() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(8_322);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    let stream = ok(buffer.ensure_recovery());
    stream.fail_next_append_dir_sync();
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));

    let deadline = Instant::now() + Duration::from_secs(2);
    while !buffer.checkpoint_degraded() && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(buffer.checkpoint_degraded());
    assert_eq!(buffer.durable_revision().raw(), 0);
    let journal = stream.journal_path();
    let committed_len = ok(fs::metadata(&journal)).len();
    ok(buffer.retry_recovery());
    assert_eq!(buffer.durable_revision().raw(), 1);
    assert_eq!(ok(fs::metadata(&journal)).len(), committed_len);
    drop(buffer);
    drop(stream);
}

#[test]
fn j13_retry_after_post_write_sync_failure_resyncs_without_duplicate() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(8_325);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    let stream = ok(buffer.ensure_recovery());
    stream.fail_next_append_sync();
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));

    let deadline = Instant::now() + Duration::from_secs(2);
    while !buffer.checkpoint_degraded() && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(buffer.checkpoint_degraded());
    assert_eq!(buffer.durable_revision().raw(), 0);
    let journal = stream.journal_path();
    let committed_len = ok(fs::metadata(&journal)).len();
    ok(buffer.retry_recovery());
    assert_eq!(buffer.durable_revision().raw(), 1);
    assert!(!buffer.checkpoint_degraded());
    assert_eq!(ok(fs::metadata(&journal)).len(), committed_len);
    drop(buffer);
    drop(stream);

    let recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "b");
    assert_eq!(recovered.revision().raw(), 1);
}

#[test]
fn first_edit_rejects_a_baseline_that_diverged_after_open() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open(&path));
    ok(fs::write(&path, b"external"));

    assert_eq!(
        buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"),
        Err(BufferError::ExternalConflict)
    );
    assert_eq!(ok(buffer.read_text()), "a");
    assert_eq!(ok(fs::read(&path)), b"external");
}

#[test]
fn ordinary_reopen_does_not_collide_with_an_old_rev42_manifest() {
    let directory = TestDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(8_350);
    let old = ok(RecoveryStream::open(
        &path,
        id,
        RecoveryId::from_bytes([0x42; 16]),
    ));
    let old_id = old.recovery_id();
    let manifest = old.manifest();
    let rev42 = RecoveryManifest::at_savepoint(
        old_id,
        manifest.baseline(),
        manifest.active_generation(),
        DocumentRevision::new(42),
        HistoryStateId::new(42),
    );
    ok(super::manifest::write_manifest(
        &old.paths().manifest_path(),
        &rev42,
        id,
    ));
    let manifest_path = old.paths().manifest_path();
    let old_bytes = ok(fs::read(&manifest_path));
    drop(old);

    let discovered = ok(RecoveryStream::open_existing(&path, id));
    assert_ne!(discovered.recovery_id(), old_id);
    assert_eq!(discovered.manifest().saved_rev(), DocumentRevision::INITIAL);
    drop(discovered);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let current = buffer
        .recovery_stream
        .as_ref()
        .unwrap_or_else(|| panic!("missing fresh stream"));
    assert_ne!(current.recovery_id(), old_id);
    assert_eq!(current.manifest().saved_rev(), DocumentRevision::INITIAL);
    assert_eq!(ok(fs::read(&manifest_path)), old_bytes);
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

#[test]
fn save_uses_pinned_metadata_and_retains_concurrent_metadata_edits() {
    let directory = TestDir::new();
    let path = directory.file("metadata.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open(&path));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    buffer.set_encoding(TextEncoding::Utf16Le);
    buffer.set_has_bom(true);
    buffer.set_line_ending(LineEnding::CrLf);

    let completion = session.publish(&SaveFaults::default());
    assert!(matches!(
        ok(buffer.complete_save(completion)),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(ok(fs::read(&path)), b"b");
    assert_eq!(buffer.metadata().encoding(), TextEncoding::Utf16Le);
    assert!(buffer.metadata().has_bom());
    assert_eq!(buffer.metadata().line_ending(), LineEnding::CrLf);
    assert!(buffer.is_metadata_dirty());
    assert_eq!(ok(buffer.read_text()), "b");

    assert!(matches!(ok(buffer.save()), SaveOutcome::Committed { .. }));
    let published = ok(fs::read(&path));
    assert!(published.starts_with(&[0xff, 0xfe]));
    assert!(!buffer.is_metadata_dirty());
}

#[test]
fn editable_snapshot_save_targets_the_original_logical_file() {
    let directory = TestDir::new();
    let path = directory.file("logical.txt");
    ok(fs::write(&path, b"live"));
    let mut buffer = ok(TextBuffer::open_live_read_only(&path));
    let snapshot = ok(buffer.create_editable_snapshot());
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(4), "new"));

    assert!(matches!(ok(buffer.save()), SaveOutcome::Committed { .. }));
    assert_eq!(ok(fs::read(&path)), b"new");
    assert_eq!(ok(fs::read(&snapshot)), b"live");
}

/// Ensures recovered dirtiness blocks destructive external reloads before another edit.
#[test]
fn recovered_edits_survive_external_change_check() {
    let directory = TestDir::new();
    let path = directory.file("recovered-external.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(8_360);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(1), ByteOffset(1), "b"));
    ok(buffer.apply_edit(ByteOffset(2), ByteOffset(2), "c"));
    ok(buffer.flush_recovery());
    let stream = buffer
        .recovery_stream
        .as_ref()
        .map(std::sync::Arc::clone)
        .unwrap_or_else(|| panic!("missing stream"));
    let journal = stream.journal_path();
    drop(buffer);
    drop(stream);

    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "abc");
    let wal_before = ok(fs::read(&journal));
    ok(fs::write(&path, b"X"));
    let outcome = ok(recovered.check_external_change());

    assert!(matches!(outcome, ExternalChange::Conflict { .. }));
    assert_eq!(ok(recovered.read_text()), "abc");
    assert!(recovered.is_dirty());
    assert_eq!(ok(fs::read(&journal)), wal_before);
}

/// Ensures pending BOM output metadata never changes immutable source decoding.
#[test]
fn editable_snapshot_preserves_bomless_utf16le_content() {
    let directory = TestDir::new();
    let path = directory.file("bomless-utf16le.txt");
    ok(fs::write(&path, [0x41, 0x00, 0x42, 0x00]));
    let mut buffer = ok(TextBuffer::open_live_read_only(&path));
    assert_eq!(buffer.metadata().encoding(), TextEncoding::Utf16Le);
    buffer.set_has_bom(true);
    let _snapshot = ok(buffer.create_editable_snapshot());

    assert_eq!(ok(buffer.read_text()), "AB");
    assert!(matches!(ok(buffer.save()), SaveOutcome::Committed { .. }));
    assert_eq!(ok(fs::read(&path)), b"\xff\xfeA\0B\0");
    let reloaded = ok(TextBuffer::open(&path));
    assert!(reloaded.metadata().has_bom());
    assert_eq!(ok(reloaded.read_text()), "AB");
}

/// Ensures enabling a UTF-8 BOM cannot consume leading content bytes.
#[test]
fn editable_snapshot_preserves_bomless_utf8_content() {
    let directory = TestDir::new();
    let path = directory.file("bomless-utf8.txt");
    ok(fs::write(&path, b"hello"));
    let mut buffer = ok(TextBuffer::open_live_read_only(&path));
    buffer.set_has_bom(true);
    let _snapshot = ok(buffer.create_editable_snapshot());

    assert_eq!(ok(buffer.read_text()), "hello");
    assert!(matches!(ok(buffer.save()), SaveOutcome::Committed { .. }));
    assert_eq!(ok(fs::read(&path)), b"\xef\xbb\xbfhello");
    let reloaded = ok(TextBuffer::open(&path));
    assert!(reloaded.metadata().has_bom());
    assert_eq!(ok(reloaded.read_text()), "hello");
}
