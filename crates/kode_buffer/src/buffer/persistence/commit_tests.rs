// @author kongweiguang
#![deny(unsafe_code)]

//! Post-commit append outcome regressions for optional cache and metadata faults.

use std::fs;

use super::durability_support::{TestDir, ok};
use crate::buffer::piece_table::PieceTable;
use crate::{
    ByteOffset, DocumentId, DocumentRevision, Edit, RecoveryError, RecoveryId, RecoveryStream,
};

fn append_revision(stream: &RecoveryStream, revision: u64, before: &str, after: &str) {
    let mut current = ok(PieceTable::from_text(before));
    let edit = Edit::new(ByteOffset(0), ByteOffset(before.len() as u64), after);
    ok(current.replace(edit.start(), edit.end(), edit.replacement()));
    ok(stream.append_transaction(DocumentRevision::new(revision), &[edit], &current));
}

#[test]
fn rw4_post_commit_metadata_failure_is_typed_and_retry_succeeds() {
    let directory = TestDir::new("post-commit-metadata");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let stream = ok(RecoveryStream::open_with_root(
        &directory.0,
        &target,
        DocumentId::new(9_420),
        RecoveryId::from_bytes([0x51; 16]),
    ));
    let mut current = ok(PieceTable::from_text("a"));
    let edit = Edit::new(ByteOffset(0), ByteOffset(1), "b");
    ok(current.replace(edit.start(), edit.end(), edit.replacement()));
    stream.fail_next_append_metadata();
    let result = stream.append_transaction(
        DocumentRevision::new(1),
        std::slice::from_ref(&edit),
        &current,
    );
    assert!(matches!(result, Err(RecoveryError::DurabilityUncertain)));
    ok(stream.append_transaction(DocumentRevision::new(1), &[edit], &current));
    assert!(stream.journal_path().exists());
}

#[test]
fn rw4_cache_construction_and_reopen_failures_degrade_to_rescan() {
    let directory = TestDir::new("post-commit-cache");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let stream = ok(RecoveryStream::open_with_root(
        &directory.0,
        &target,
        DocumentId::new(9_421),
        RecoveryId::from_bytes([0x52; 16]),
    ));
    super::journal::fail_next_cache_build();
    append_revision(&stream, 1, "a", "b");
    super::journal::fail_next_cache_build();
    append_revision(&stream, 2, "b", "c");
    append_revision(&stream, 3, "c", "d");
    super::journal::fail_next_cache_build();
    append_revision(&stream, 4, "d", "e");
    assert!(matches!(
        ok(stream.inspect()),
        crate::RecoveryStatus::RecoveryAvailable { revision, .. } if revision.raw() == 4
    ));
}
