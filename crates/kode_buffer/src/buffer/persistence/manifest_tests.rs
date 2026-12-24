// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic manifest, generation rotation, and J07–J10 crash tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::{
    ByteOffset, DocumentId, DocumentRevision, Edit, HistoryStateId, RecoveryId, RecoveryStream,
    SaveIntent, WalGeneration,
};

use super::manifest::{ContentDigest, RecoveryStatus, SaveOperationId};
use super::stream::{CleanupPolicy, Rotation};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-b02-manifest-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("{error}"));
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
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

fn fingerprint(path: &Path) -> FileFingerprint {
    ok(crate::buffer::mmap_win32::fingerprint(path))
}

fn digest(path: &Path) -> ContentDigest {
    let encoded = super::save::file_hash(path).unwrap_or_else(|| panic!("missing digest"));
    ContentDigest::new(encoded.hash, encoded.length)
}

fn stream(root: &Path, target: &Path, id: DocumentId) -> RecoveryStream {
    ok(RecoveryStream::open_with_root(
        root,
        target,
        id,
        RecoveryId::from_bytes([0x42; 16]),
    ))
}

fn append(stream: &RecoveryStream, revision: u64, before: &str, after: &str) {
    let mut current = ok(PieceTable::from_text(before));
    let edit = Edit::new(ByteOffset(0), ByteOffset(before.len() as u64), after);
    ok(current.replace(edit.start(), edit.end(), edit.replacement()));
    ok(stream.append_transaction(DocumentRevision::new(revision), &[edit], &current));
}

fn intent(stream: &RecoveryStream, saved_rev: u64, expected: ContentDigest) -> SaveIntent {
    let manifest = stream.manifest();
    SaveIntent::new(
        manifest.recovery_id(),
        ok(stream.next_operation()),
        manifest.baseline(),
        DocumentRevision::new(saved_rev),
        HistoryStateId::new(saved_rev + 1),
        expected,
        manifest.active_generation(),
    )
}

fn recover(
    root: &Path,
    target: &Path,
    id: DocumentId,
    baseline: &str,
) -> (String, super::RecoveryReport) {
    let stream = ok(RecoveryStream::open_existing_with_root(root, target, id));
    let mut table = ok(PieceTable::from_text(baseline));
    let report = ok(stream.recover_report(&mut table));
    (ok(table.read_text()), report)
}

fn publish_intent(stream: &RecoveryStream, intent: &SaveIntent) {
    let guard = ok(stream.begin_publication());
    ok(guard.persist_save_intent(intent));
}

fn rotate_published(
    stream: &RecoveryStream,
    target: &Path,
    text: &str,
    intent: &SaveIntent,
) -> Rotation {
    let guard = ok(stream.begin_publication());
    ok(guard.persist_save_intent(intent));
    ok(fs::write(target, text));
    let identity = fingerprint(target);
    ok(guard.mark_published(identity));
    ok(guard.rotate(identity, digest(target)))
}

#[test]
fn manifest_intent_round_trip_preserves_identity_and_savepoint() {
    let directory = TestDir::new();
    let target = directory.path("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_101);
    let stream = stream(&directory.0, &target, id);
    let expected = digest(&target);
    let intent = intent(&stream, 1, expected);
    publish_intent(&stream, &intent);
    let manifest = stream.manifest();
    let pending = manifest
        .pending_save()
        .unwrap_or_else(|| panic!("missing intent"));
    assert_eq!(pending.recovery_id(), manifest.recovery_id());
    assert_eq!(pending.saved_rev().raw(), 1);
    assert_eq!(pending.saved_history_state().raw(), 2);
    assert_eq!(pending.expected_digest(), expected);
    assert_eq!(manifest.active_generation(), WalGeneration::FIRST);
}

#[test]
fn j07_old_baseline_replays_full_sequence_and_published_baseline_filters() {
    for published in [false, true] {
        let directory = TestDir::new();
        let target = directory.path("doc.txt");
        ok(fs::write(&target, b"a"));
        let id = DocumentId::new(if published { 8_111 } else { 8_110 });
        let stream = stream(&directory.0, &target, id);
        append(&stream, 1, "a", "b");
        append(&stream, 2, "b", "c");
        let expected_path = directory.path("expected.txt");
        ok(fs::write(&expected_path, b"b"));
        let intent = intent(&stream, 1, digest(&expected_path));
        publish_intent(&stream, &intent);
        if published {
            ok(fs::write(&target, b"b"));
            let guard = ok(stream.begin_publication());
            let identity = fingerprint(&target);
            ok(guard.mark_published(identity));
        }
        drop(stream);
        let (text, report) = recover(&directory.0, &target, id, if published { "b" } else { "a" });
        assert_eq!(text, "c");
        assert_eq!(report.revision().raw(), 2);
        assert_eq!(report.saved_revision().raw(), if published { 1 } else { 0 });
    }
}

#[test]
fn j08_rotation_preserves_all_concurrent_transactions() {
    let directory = TestDir::new();
    let target = directory.path("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_120);
    let stream = stream(&directory.0, &target, id);
    append(&stream, 1, "a", "b");
    append(&stream, 2, "b", "c");
    append(&stream, 3, "c", "d");
    append(&stream, 4, "d", "e");
    let expected_path = directory.path("expected.txt");
    ok(fs::write(&expected_path, b"b"));
    let intent = intent(&stream, 1, digest(&expected_path));
    let _rotation = rotate_published(&stream, &target, "b", &intent);
    drop(stream);
    let (text, report) = recover(&directory.0, &target, id, "b");
    assert_eq!(text, "e");
    assert_eq!(report.revision().raw(), 4);
    assert_eq!(report.saved_revision().raw(), 1);
}

#[test]
fn j09_crash_after_replace_before_rotation_finishes_rotation_on_recovery() {
    let directory = TestDir::new();
    let target = directory.path("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_130);
    let stream = stream(&directory.0, &target, id);
    append(&stream, 1, "a", "b");
    append(&stream, 2, "b", "c");
    let expected_path = directory.path("expected.txt");
    ok(fs::write(&expected_path, b"b"));
    let intent = intent(&stream, 1, digest(&expected_path));
    publish_intent(&stream, &intent);
    ok(fs::write(&target, b"b"));
    drop(stream);
    let (text, report) = recover(&directory.0, &target, id, "b");
    assert_eq!(text, "c");
    assert_eq!(report.revision().raw(), 2);
    assert_eq!(report.saved_revision().raw(), 1);
    assert!(report.manifest().pending_save().is_none());
    assert!(report.manifest().active_generation() > WalGeneration::FIRST);

    let stream = ok(RecoveryStream::open_existing_with_root(
        &directory.0,
        &target,
        id,
    ));
    append(&stream, 3, "c", "d");
    drop(stream);
    let (text, report) = recover(&directory.0, &target, id, "b");
    assert_eq!(text, "d");
    assert_eq!(report.revision().raw(), 3);
}

#[test]
fn j01_incomplete_active_header_falls_back_without_damaging_artifact() {
    let directory = TestDir::new();
    let target = directory.path("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_135);
    let stream = stream(&directory.0, &target, id);
    append(&stream, 1, "a", "b");
    append(&stream, 2, "b", "c");
    let expected_path = directory.path("expected.txt");
    ok(fs::write(&expected_path, b"b"));
    let intent = intent(&stream, 1, digest(&expected_path));
    let rotation = rotate_published(&stream, &target, "b", &intent);
    let original = ok(fs::read(&rotation.new_path));
    ok(fs::write(&rotation.new_path, &original[..20]));
    let damaged = ok(fs::read(&rotation.new_path));
    drop(stream);

    let (text, report) = recover(&directory.0, &target, id, "b");
    assert_eq!(text, "c");
    assert_eq!(report.revision().raw(), 2);
    assert!(matches!(
        report.status(),
        RecoveryStatus::RecoveryAvailable { generation, .. }
            if *generation > rotation.new_generation
    ));
    assert_eq!(
        report.manifest().quarantined_generation(),
        Some(rotation.new_generation)
    );
    assert_eq!(ok(fs::read(&rotation.new_path)), damaged);

    let stream = ok(RecoveryStream::open_existing_with_root(
        &directory.0,
        &target,
        id,
    ));
    append(&stream, 3, "c", "d");
    drop(stream);
    let recovery_directory = rotation
        .new_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_default();
    let _ = ok(super::cleanup_stale_directory(&recovery_directory));
    assert_eq!(ok(fs::read(&rotation.new_path)), damaged);

    let (text, report) = recover(&directory.0, &target, id, "b");
    assert_eq!(text, "d");
    assert_eq!(report.revision().raw(), 3);
    assert_eq!(ok(fs::read(&rotation.new_path)), damaged);
}

#[test]
fn j10_crash_after_rotation_before_cleanup_uses_new_generation_and_cleans_stale() {
    let directory = TestDir::new();
    let target = directory.path("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_140);
    let stream = stream(&directory.0, &target, id);
    append(&stream, 1, "a", "b");
    append(&stream, 2, "b", "c");
    let expected_path = directory.path("expected.txt");
    ok(fs::write(&expected_path, b"b"));
    let intent = intent(&stream, 1, digest(&expected_path));
    let rotation = rotate_published(&stream, &target, "b", &intent);
    let recovery_directory = stream.paths().directory().to_path_buf();
    assert!(rotation.old_path.exists());
    assert!(rotation.new_path.exists());
    drop(stream);
    let (text, report) = recover(&directory.0, &target, id, "b");
    assert_eq!(text, "c");
    assert_eq!(report.revision().raw(), 2);
    let cleanup = ok(super::cleanup_stale_directory(&recovery_directory));
    assert_eq!(cleanup.removed, 1);
    assert!(!rotation.old_path.exists());
    assert!(rotation.new_path.exists());
    assert!(matches!(
        report.status(),
        RecoveryStatus::RecoveryAvailable { .. }
    ));
}

#[test]
fn exhausted_operation_id_is_not_reused_after_reopen() {
    let directory = TestDir::new();
    let target = directory.path("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_150);
    let stream = stream(&directory.0, &target, id);
    let manifest = stream.manifest();
    let intent = SaveIntent::new(
        manifest.recovery_id(),
        SaveOperationId::new(u64::MAX),
        manifest.baseline(),
        DocumentRevision::new(1),
        HistoryStateId::new(2),
        digest(&target),
        manifest.active_generation(),
    );
    publish_intent(&stream, &intent);
    drop(stream);
    let reopened = ok(RecoveryStream::open_existing_with_root(
        &directory.0,
        &target,
        id,
    ));
    assert!(reopened.next_operation().is_err());
}

#[test]
fn cleanup_does_not_remove_records_appended_after_rotation() {
    let directory = TestDir::new();
    let target = directory.path("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_160);
    let stream = stream(&directory.0, &target, id);
    append(&stream, 1, "a", "b");
    let expected_path = directory.path("expected.txt");
    ok(fs::write(&expected_path, b"b"));
    let intent = intent(&stream, 1, digest(&expected_path));
    let rotation = rotate_published(&stream, &target, "b", &intent);
    assert_eq!(rotation.copied_groups, 0);
    append(&stream, 2, "b", "c");
    let guard = ok(stream.begin_publication());
    ok(guard.cleanup(&rotation, CleanupPolicy::RetireOldAndEmpty));
    assert!(rotation.new_path.exists());
    drop(guard);
    drop(stream);
    let (text, report) = recover(&directory.0, &target, id, "b");
    assert_eq!(text, "c");
    assert_eq!(report.revision().raw(), 2);
}

#[test]
fn oversized_manifest_is_rejected_before_wire_decoding() {
    let directory = TestDir::new();
    let path = directory.path("huge.manifest");
    ok(fs::write(&path, vec![0_u8; 64 * 1024 + 25]));
    assert!(super::manifest::read_manifest(&path).is_err());
}

#[test]
fn operation_ids_are_monotonic_and_never_wrap() {
    let first = SaveOperationId::new(1);
    assert_eq!(first.next().map(|value| value.raw()), Some(2));
    assert_eq!(SaveOperationId::new(u64::MAX).next(), None);
}
