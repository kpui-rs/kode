// @author kongweiguang
#![deny(unsafe_code)]

//! Round 3 replay normalization and aggregate-budget regression tests.

use std::fs;

use super::durability_support::*;
use crate::{ByteOffset, DocumentId, Edit, EditTransaction, TextBuffer, UndoTree};

#[test]
fn p1_13_adjacent_deletions_recover_through_normalized_undo_tree() {
    let directory = TestDir::new("normalized-recovery-undo");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"ab"));
    let id = DocumentId::new(9_101);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    let transaction = EditTransaction::new(
        buffer.revision(),
        vec![
            Edit::new(ByteOffset(0), ByteOffset(1), ""),
            Edit::new(ByteOffset(1), ByteOffset(2), ""),
        ],
        None,
        None,
    );
    ok(buffer.apply_transaction(&transaction));
    ok(buffer.flush_recovery());
    assert_eq!(ok(buffer.read_text()), "");
    drop(buffer);

    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "");
    let mut history = UndoTree::new();
    assert!(ok(history.undo_recovered(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), "ab");
    assert!(!recovered.is_dirty());
    assert!(ok(history.redo(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), "");
    assert!(recovered.is_dirty());
    assert!(ok(history.undo(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), "ab");
    assert!(!recovered.is_dirty());
}

#[test]
fn p1_14_aggregate_budget_marks_undo_unavailable_without_blocking_replay() {
    let directory = TestDir::new("aggregate-undo-budget");
    let path = directory.file("doc.txt");
    let mib = 1024 * 1024;
    ok(fs::write(&path, "a".repeat(17 * mib)));
    let id = DocumentId::new(9_102);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    let edits: Vec<Edit> = (0..17)
        .map(|index| {
            let start = (index * mib) as u64;
            Edit::new(ByteOffset(start), ByteOffset(start + 1), "x".repeat(mib))
        })
        .collect();
    let transaction = EditTransaction::new(buffer.revision(), edits, None, None);
    ok(buffer.apply_transaction(&transaction));
    ok(buffer.flush_recovery());
    let expected = ok(buffer.read_text());
    drop(buffer);

    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), expected);
    assert_eq!(
        recovered.recovered_undo_unavailable_reason(),
        Some("aggregate recovered undo budget exceeded")
    );
    let mut history = UndoTree::new();
    assert!(!ok(history.undo_recovered(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), expected);
}
