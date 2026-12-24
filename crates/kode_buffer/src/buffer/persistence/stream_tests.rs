// @author kongweiguang
#![deny(unsafe_code)]

//! J14 and J17–J19 lock, legacy, discard, and stale-cleanup regression tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::piece_table::PieceTable;
use crate::{
    ByteOffset, DocumentId, DocumentRevision, Edit, RecoveryError, RecoveryId, RecoveryStatus,
    RecoveryStream, WalGeneration,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-b02-stream-{}-{serial}", std::process::id()));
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

fn open(root: &Path, target: &Path, id: DocumentId, byte: u8) -> RecoveryStream {
    ok(RecoveryStream::open_with_root(
        root,
        target,
        id,
        RecoveryId::from_bytes([byte; 16]),
    ))
}

fn append(stream: &RecoveryStream, before: &str, after: &str) {
    append_revision(stream, 1, before, after);
}

fn append_revision(stream: &RecoveryStream, revision: u64, before: &str, after: &str) {
    let mut current = ok(PieceTable::from_text(before));
    let edit = Edit::new(ByteOffset(0), ByteOffset(before.len() as u64), after);
    ok(current.replace(edit.start(), edit.end(), edit.replacement()));
    ok(stream.append_transaction(DocumentRevision::new(revision), &[edit], &current));
}

#[test]
fn j13_retry_resyncs_only_the_exact_committed_payload() {
    let directory = TestDir::new();
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let stream = open(&directory.0, &target, DocumentId::new(8_205), 9);
    append(&stream, "a", "b");
    let journal = stream.journal_path();
    let committed_len = ok(fs::metadata(&journal)).len();

    let mut different = ok(PieceTable::from_text("a"));
    let edit = Edit::new(ByteOffset(0), ByteOffset(1), "x");
    ok(different.replace(edit.start(), edit.end(), edit.replacement()));
    assert!(
        stream
            .append_transaction(
                DocumentRevision::new(1),
                std::slice::from_ref(&edit),
                &different
            )
            .is_err()
    );
    assert_eq!(ok(fs::metadata(&journal)).len(), committed_len);

    let mut matching = ok(PieceTable::from_text("a"));
    let edit = Edit::new(ByteOffset(0), ByteOffset(1), "b");
    ok(matching.replace(edit.start(), edit.end(), edit.replacement()));
    ok(stream.append_transaction(DocumentRevision::new(1), &[edit], &matching));
    assert_eq!(ok(fs::metadata(&journal)).len(), committed_len);
}

#[test]
fn p21_append_cache_avoids_full_rescans_on_hot_path() {
    let directory = TestDir::new();
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let stream = open(&directory.0, &target, DocumentId::new(8_206), 10);
    append(&stream, "a", "b");
    let before = super::journal::production_scan_count();
    append_revision(&stream, 2, "b", "c");
    append_revision(&stream, 3, "c", "d");
    let after = super::journal::production_scan_count();
    #[cfg(windows)]
    assert_eq!(after, before);
    #[cfg(not(windows))]
    assert!(after > before, "portable appends must rescan safely");
}

#[test]
fn j14_independent_streams_open_the_same_target_without_interference() {
    let directory = TestDir::new();
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_201);
    let first = open(&directory.0, &target, id, 1);
    append(&first, "a", "b");
    let before = ok(fs::read(first.journal_path()));
    let second = open(&directory.0, &target, id, 2);
    assert_ne!(first.paths().lock_path(), second.paths().lock_path());
    assert_ne!(first.journal_path(), second.journal_path());
    append(&second, "a", "second");
    assert_eq!(ok(fs::read(first.journal_path())), before);

    let mut first_table = ok(PieceTable::from_text("a"));
    let first_status = ok(first.recover(&mut first_table));
    assert!(matches!(
        first_status,
        RecoveryStatus::RecoveryAvailable { .. }
    ));
    assert_eq!(ok(first_table.read_text()), "b");
    let mut second_table = ok(PieceTable::from_text("a"));
    let second_status = ok(second.recover(&mut second_table));
    assert!(matches!(
        second_status,
        RecoveryStatus::RecoveryAvailable { .. }
    ));
    assert_eq!(ok(second_table.read_text()), "second");
}

#[test]
fn j17_legacy_v2_requires_confirmation_and_is_never_overwritten() {
    let directory = TestDir::new();
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_210);
    let legacy = ok(super::journal::journal_path(&target, id));
    if let Some(parent) = legacy.parent() {
        ok(fs::create_dir_all(parent));
    }
    let mut bytes = b"KODEJ02\0".to_vec();
    bytes.extend_from_slice(&[7_u8; 44]);
    ok(fs::write(&legacy, &bytes));
    let result =
        RecoveryStream::open_with_root(&directory.0, &target, id, RecoveryId::from_bytes([3; 16]));
    assert!(matches!(
        result,
        Err(RecoveryError::LegacyV2ConfirmationRequired(_))
    ));
    assert_eq!(ok(fs::read(legacy)), bytes);
    let status = ok(RecoveryStream::inspect_target(&target, id));
    assert!(matches!(
        status,
        RecoveryStatus::LegacyV2ConfirmationRequired { .. }
    ));
}

#[test]
fn j17b_legacy_is_detected_even_when_a_manifest_exists() {
    let directory = TestDir::new();
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_215);
    let stream = open(&directory.0, &target, id, 6);
    append(&stream, "a", "b");
    let manifest_path = stream.paths().manifest_path();
    let manifest_before = ok(fs::read(&manifest_path));
    drop(stream);
    let legacy = ok(super::journal::journal_path(&target, id));
    if let Some(parent) = legacy.parent() {
        ok(fs::create_dir_all(parent));
    }
    ok(fs::write(&legacy, b"KODEJ02\0legacy"));
    let result = RecoveryStream::open_existing_with_root(&directory.0, &target, id);
    assert!(matches!(
        result,
        Err(RecoveryError::LegacyV2ConfirmationRequired(_))
    ));
    assert_eq!(ok(fs::read(manifest_path)), manifest_before);
}

#[test]
fn j18_discard_is_terminal_and_reopen_uses_a_fresh_recovery_id() {
    let directory = TestDir::new();
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_220);
    let stream = open(&directory.0, &target, id, 4);
    append(&stream, "a", "b");
    let journal = stream.journal_path();
    let discarded_id = stream.recovery_id();
    let _intent = ok(stream.persist_discard_intent());
    let discarded_bytes = ok(fs::read(&journal));
    assert!(journal.exists());
    drop(stream);

    let exact = RecoveryStream::open_with_root(&directory.0, &target, id, discarded_id);
    assert!(matches!(exact, Err(RecoveryError::Discarded)));
    let reopened = ok(RecoveryStream::open_existing_with_root(
        &directory.0,
        &target,
        id,
    ));
    assert_ne!(reopened.recovery_id(), discarded_id);
    assert_ne!(reopened.journal_path(), journal);
    let mut table = ok(PieceTable::from_text("a"));
    let report = ok(reopened.recover_report(&mut table));
    assert!(matches!(report.status(), RecoveryStatus::Clean));
    assert_eq!(ok(table.read_text()), "a");
    assert_eq!(report.revision().raw(), 0);
    assert_eq!(ok(fs::read(&journal)), discarded_bytes);
}

#[test]
fn j19_cleanup_skips_locked_active_stream_and_preserves_active_generation() {
    let directory = TestDir::new();
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(8_230);
    let stream = open(&directory.0, &target, id, 5);
    append(&stream, "a", "b");
    let active = stream.journal_path();
    let active_bytes = ok(fs::read(&active));
    let stale = stream.paths().journal_path(WalGeneration::new(99));
    ok(fs::write(&stale, b"stale"));
    let recovery_directory = stream.paths().directory().to_path_buf();
    let locked = ok(super::cleanup_stale_directory(&recovery_directory));
    assert!(locked.skipped >= 1);
    assert_eq!(ok(fs::read(&active)), active_bytes);
    assert!(stale.exists());
    drop(stream);
    let unlocked = ok(super::cleanup_stale_directory(&recovery_directory));
    assert_eq!(unlocked.removed, 1);
    assert!(!stale.exists());
    assert_eq!(ok(fs::read(&active)), active_bytes);
}
