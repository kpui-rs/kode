// @author kongweiguang
#![deny(unsafe_code)]

//! Shared fixtures for Round 3 production-path regression tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::buffer::piece_table::PieceTable;
use crate::{ByteOffset, DocumentRevision, Edit, RecoveryStream, SaveIntent, TextBuffer};

use super::manifest::ContentDigest;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

pub(super) struct TestDir(pub(super) PathBuf);

impl TestDir {
    pub(super) fn new(label: &str) -> Self {
        let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-rw3-{label}-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("{error}"));
        Self(path)
    }

    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

pub(super) fn append(stream: &RecoveryStream, revision: u64, before: &str, after: &str) {
    let mut current = ok(PieceTable::from_text(before));
    let edit = Edit::new(ByteOffset(0), ByteOffset(before.len() as u64), after);
    ok(current.replace(edit.start(), edit.end(), edit.replacement()));
    ok(stream.append_transaction(DocumentRevision::new(revision), &[edit], &current));
}

pub(super) fn digest(path: &Path) -> ContentDigest {
    let encoded = super::save::file_hash(path).unwrap_or_else(|| panic!("missing digest"));
    ContentDigest::new(encoded.hash, encoded.length)
}

pub(super) fn make_intent(
    stream: &RecoveryStream,
    saved_rev: u64,
    expected: ContentDigest,
) -> SaveIntent {
    let manifest = stream.manifest();
    SaveIntent::new(
        manifest.recovery_id(),
        ok(stream.next_operation()),
        manifest.baseline(),
        DocumentRevision::new(saved_rev),
        manifest.saved_history_state(),
        expected,
        manifest.active_generation(),
    )
}

pub(super) fn wait_degraded(buffer: &TextBuffer) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !buffer.checkpoint_degraded() && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(buffer.checkpoint_degraded());
}
