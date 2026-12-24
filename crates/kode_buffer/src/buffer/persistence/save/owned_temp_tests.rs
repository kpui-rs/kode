// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for owned temporary files, digest adoption, and hardlink identity.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::owned_temp::OwnedTempFile;
use crate::buffer::mmap_paged;
use crate::{
    BufferError, ByteOffset, SaveFaults, SaveOutcome, SavePhase, SourceConsistencyPolicy,
    TextBuffer,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-b3-{label}-{}-{serial}", std::process::id()));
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

fn write(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap_or_else(|error| panic!("{error}"));
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("{error}"))
}

fn modified(path: &Path) -> std::time::SystemTime {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn create_at_preserves_a_preexisting_foreign_candidate() {
    let directory = TestDir::new("collision");
    let target = directory.file("document.txt");
    write(&target, b"target");
    let candidate = directory.file(".document.txt.kode-1-foreign.tmp");
    write(&candidate, b"foreign");

    let result = OwnedTempFile::create_at(&candidate);
    assert_eq!(
        result.err().map(|error| error.kind()),
        Some(std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(read(&candidate), b"foreign");
}

/// Verifies foreign pathname preservation and platform-specific owned-inode cleanup.
#[test]
fn drop_preserves_foreign_path_and_deletes_the_owned_handle() {
    let directory = TestDir::new("replaced");
    let target = directory.file("document.txt");
    write(&target, b"target");
    let candidate = directory.file(".document.txt.kode-2-owner.tmp");
    let owner = OwnedTempFile::create_at(&candidate).unwrap_or_else(|error| panic!("{error}"));
    let owner_path = owner.path().to_path_buf();
    let moved = directory.file("moved-owner.tmp");
    fs::rename(&owner_path, &moved).unwrap_or_else(|error| panic!("{error}"));
    write(&owner_path, b"foreign-replacement");

    drop(owner);

    assert_eq!(read(&owner_path), b"foreign-replacement");
    #[cfg(windows)]
    assert!(!moved.exists());
    #[cfg(unix)]
    assert_eq!(read(&moved), b"");
}

#[test]
fn drop_removes_the_owned_temp_when_identity_matches() {
    let directory = TestDir::new("cleanup");
    let target = directory.file("document.txt");
    write(&target, b"target");
    let candidate = directory.file(".document.txt.kode-3-owner.tmp");
    let mut owner = OwnedTempFile::create_at(&candidate).unwrap_or_else(|error| panic!("{error}"));
    owner
        .file_mut()
        .unwrap_or_else(|error| panic!("{error}"))
        .write_all(b"temporary")
        .unwrap_or_else(|error| panic!("{error}"));
    let owner_path = owner.path().to_path_buf();

    drop(owner);

    assert!(!owner_path.exists());
}

#[test]
fn disarm_leaves_the_path_for_atomic_publication() {
    let directory = TestDir::new("disarm");
    let target = directory.file("document.txt");
    write(&target, b"target");
    let candidate = directory.file(".document.txt.kode-4-owner.tmp");
    let owner = OwnedTempFile::create_at(&candidate).unwrap_or_else(|error| panic!("{error}"));
    let owner_path = owner.path().to_path_buf();

    owner.disarm();

    assert!(owner_path.exists());
}

#[test]
fn snapshot_copy_never_clobbers_an_existing_destination() {
    let directory = TestDir::new("snapshot");
    let source = directory.file("live.txt");
    let destination = directory.file("snapshot.base");
    write(&source, b"live-content");
    write(&destination, b"foreign");

    let conflict = mmap_paged::copy_editable_snapshot(&source, &destination);
    assert!(matches!(conflict, Err(BufferError::ExternalConflict)));
    assert_eq!(read(&destination), b"foreign");

    fs::remove_file(&destination).unwrap_or_else(|error| panic!("{error}"));
    let created = mmap_paged::copy_editable_snapshot(&source, &destination)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(created.path(), destination.as_path());
    assert_eq!(read(&destination), b"live-content");

    let again = mmap_paged::copy_editable_snapshot(&source, &destination);
    assert!(matches!(again, Err(BufferError::ExternalConflict)));
    assert_eq!(read(&destination), b"live-content");
}

#[test]
fn same_size_same_mtime_external_edit_is_a_conflict() {
    let directory = TestDir::new("a05");
    let path = directory.file("same-size.txt");
    write(&path, b"aaaa");
    let original_modified = modified(&path);
    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(4), "zzzz")
        .unwrap_or_else(|error| panic!("{error}"));

    write(&path, b"bbbb");
    let file = OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("{error}"));
    file.set_modified(original_modified)
        .unwrap_or_else(|error| panic!("{error}"));
    drop(file);

    let outcome = buffer.save().unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        outcome,
        SaveOutcome::Aborted {
            phase: SavePhase::Conflict,
            error: BufferError::ExternalConflict
        }
    ));
    assert_eq!(read(&path), b"bbbb");
}

#[test]
fn adopt_rejects_reopened_bytes_that_differ_from_the_published_digest() {
    let directory = TestDir::new("digest");
    let path = directory.file("digest.txt");
    write(&path, b"start");
    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(5), "saved")
        .unwrap_or_else(|error| panic!("{error}"));
    let session = buffer
        .begin_save()
        .unwrap_or_else(|error| panic!("{error}"));
    let completion = session.publish(&SaveFaults::default());
    assert_eq!(
        completion.phase(),
        SavePhase::Committed,
        "outcome: {:?}",
        completion.outcome()
    );
    let published_modified = modified(&path);

    write(&path, b"evil!");
    let file = OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("{error}"));
    file.set_modified(published_modified)
        .unwrap_or_else(|error| panic!("{error}"));
    drop(file);

    let outcome = buffer
        .complete_save(completion)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(outcome, SaveOutcome::RecoveryRequired { .. }));
    assert_eq!(buffer.read_text().unwrap_or_default(), "saved");
    assert_eq!(read(&path), b"evil!");
}

#[test]
fn new_file_save_publishes_without_temp_leftovers() {
    let directory = TestDir::new("new-file");
    let path = directory.file("new.txt");
    let mut buffer =
        TextBuffer::create(&path, "new content").unwrap_or_else(|error| panic!("{error}"));

    let outcome = buffer.save().unwrap_or_else(|error| panic!("{error}"));

    assert!(matches!(outcome, SaveOutcome::Committed { .. }));
    assert_eq!(read(&path), b"new content");
    let entries = fs::read_dir(&directory.0)
        .unwrap_or_else(|error| panic!("{error}"))
        .count();
    assert_eq!(entries, 1);
}

#[test]
fn foreign_temp_replacement_never_becomes_the_document() {
    let directory = TestDir::new("foreign-publish");
    let target = directory.file("document.txt");
    write(&target, b"target");
    let candidate = directory.file("owned.tmp");
    let mut owner = OwnedTempFile::create_at(&candidate).unwrap_or_else(|error| panic!("{error}"));
    owner
        .file_mut()
        .unwrap_or_else(|error| panic!("{error}"))
        .write_all(b"owned")
        .unwrap_or_else(|error| panic!("{error}"));
    let moved = directory.file("moved-owned.tmp");
    fs::rename(&candidate, &moved).unwrap_or_else(|error| panic!("{error}"));
    write(&candidate, b"foreign");

    let expected =
        super::owned_temp::target_identity(&target).unwrap_or_else(|error| panic!("{error}"));
    let result = owner.publish(&target, super::owned_temp::PublishMode::Replace, expected);
    match result {
        Ok(mut publication) => {
            assert_eq!(read(&target), b"owned");
            publication
                .commit()
                .unwrap_or_else(|error| panic!("{error}"));
        }
        Err(_) => assert_eq!(read(&target), b"target"),
    }
    assert_eq!(read(&candidate), b"foreign");
    assert_ne!(read(&target), b"foreign");
}

#[test]
fn large_same_size_same_mtime_edit_is_a_conflict() {
    let directory = TestDir::new("large-digest");
    let path = directory.file("large.txt");
    write(&path, &vec![b'a'; 32 * 1024 * 1024]);
    let original_modified = modified(&path);
    let mut buffer = TextBuffer::open_with_consistency_policy(
        &path,
        crate::DocumentId::new(77),
        Some(SourceConsistencyPolicy::OwnedMemory),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(1), "z")
        .unwrap_or_else(|error| panic!("{error}"));

    let mut file = OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("{error}"));
    file.seek(SeekFrom::Start(16 * 1024 * 1024))
        .unwrap_or_else(|error| panic!("{error}"));
    file.write_all(b"b")
        .unwrap_or_else(|error| panic!("{error}"));
    file.set_modified(original_modified)
        .unwrap_or_else(|error| panic!("{error}"));
    drop(file);

    let outcome = buffer.save().unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        outcome,
        SaveOutcome::Aborted {
            phase: SavePhase::Conflict,
            error: BufferError::ExternalConflict
        }
    ));
}

#[test]
fn large_stable_handle_save_adopts_the_verified_root() {
    let directory = TestDir::new("large-adopt");
    let path = directory.file("large.txt");
    write(&path, &vec![b'a'; 32 * 1024 * 1024]);
    #[cfg(unix)]
    {
        let live = TextBuffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            live.metadata().source_policy(),
            SourceConsistencyPolicy::LiveReadOnly
        );
    }
    #[cfg(unix)]
    let mut buffer = TextBuffer::open_with_consistency_policy(
        &path,
        crate::DocumentId::new(78),
        Some(SourceConsistencyPolicy::OwnedMemory),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    #[cfg(not(unix))]
    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(1), "z")
        .unwrap_or_else(|error| panic!("{error}"));

    let outcome = buffer.save().unwrap_or_else(|error| panic!("{error}"));
    assert!(
        matches!(outcome, SaveOutcome::Committed { .. }),
        "outcome: {outcome:?}"
    );
    assert_eq!(
        buffer
            .read_range(ByteOffset(0), ByteOffset(1))
            .unwrap_or_else(|error| panic!("{error}")),
        b"z"
    );
    let mut file = File::open(&path).unwrap_or_else(|error| panic!("{error}"));
    let mut first = [0_u8; 1];
    file.read_exact(&mut first)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(&first, b"z");
}

#[test]
fn hardlink_helper_reports_shared_inodes() {
    let directory = TestDir::new("hardlink");
    let first = directory.file("first.txt");
    let second = directory.file("second.txt");
    write(&first, b"shared");
    fs::hard_link(&first, &second).unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(mmap_paged::has_multiple_hardlinks(&first), Some(true));
    assert_eq!(mmap_paged::has_multiple_hardlinks(&second), Some(true));

    fs::remove_file(&second).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(mmap_paged::has_multiple_hardlinks(&first), Some(false));
}
