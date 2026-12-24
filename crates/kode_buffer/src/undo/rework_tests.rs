// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for document-bound history and inflight savepoint pins.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::{EditTransaction, UndoTree};
use crate::{BufferError, ByteOffset, TextBuffer};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_path() -> PathBuf {
    let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "kode-history-rework-{}-{serial}.txt",
        std::process::id()
    ))
}

fn apply(history: &mut UndoTree, buffer: &mut TextBuffer, at: u64, text: &str) {
    let transaction =
        EditTransaction::single(buffer.revision(), ByteOffset(at), ByteOffset(at), text);
    history
        .apply(buffer, transaction)
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn inflight_savepoint_prevents_typing_coalesce() {
    let path = temp_path();
    std::fs::write(&path, b"").unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    history.set_coalescing_window(Duration::from_secs(60));
    apply(&mut history, &mut buffer, 0, "a");
    let session = buffer
        .begin_save()
        .unwrap_or_else(|error| panic!("{error}"));
    apply(&mut history, &mut buffer, 1, "b");

    assert_eq!(history.undo_depth(), 2);
    assert!(
        history
            .undo(&mut buffer)
            .unwrap_or_else(|error| panic!("{error}"))
    );
    assert_eq!(
        buffer.read_text().unwrap_or_else(|error| panic!("{error}")),
        "a"
    );
    drop(session);
    let _ = std::fs::remove_file(path);
}

#[test]
fn history_rejects_a_foreign_document_without_side_effects() {
    let mut first = TextBuffer::new("").unwrap_or_else(|error| panic!("{error}"));
    let mut second = TextBuffer::new("second").unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    apply(&mut history, &mut first, 0, "a");
    let before = second.read_text().unwrap_or_else(|error| panic!("{error}"));
    let transaction = EditTransaction::single(second.revision(), ByteOffset(0), ByteOffset(0), "x");

    assert_eq!(
        history.apply(&mut second, transaction),
        Err(BufferError::StaleHistory)
    );
    assert_eq!(
        second.read_text().unwrap_or_else(|error| panic!("{error}")),
        before
    );
}
