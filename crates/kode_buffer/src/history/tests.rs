// @author kongweiguang

use std::time::{Duration, Instant};

use super::{DEFAULT_MERGE_WINDOW, GroupedHistory, MAX_UNDO_BYTES};
use crate::ByteOffset;
use crate::undo::Edit;

fn edit(start: u64, end: u64, text: &str) -> Edit {
    Edit::new(ByteOffset(start), ByteOffset(end), text)
}

#[test]
fn typing_within_merge_window_coalesces_and_seal_splits() {
    let mut history = GroupedHistory::default();
    let t0 = Instant::now();
    assert!(!history.is_dirty());

    let v1 = history.record(vec![edit(0, 0, "a")], vec![edit(0, 1, "")], None, None, t0);
    let v2 = history.record(
        vec![edit(1, 1, "b")],
        vec![edit(1, 2, "")],
        None,
        None,
        t0 + Duration::from_millis(200),
    );
    assert_eq!(v1, v2);
    assert_eq!(history.undo_len(), 1);
    assert!(history.is_dirty());

    // After merge window elapses, next edit opens a new undo transaction.
    let v3 = history.record(
        vec![edit(2, 2, "c")],
        vec![edit(2, 3, "")],
        None,
        None,
        t0 + Duration::from_millis(200) + DEFAULT_MERGE_WINDOW + Duration::from_millis(10),
    );
    assert!(v3 > v2);
    assert_eq!(history.undo_len(), 2);

    // Save seals the stack so even immediate typing opens a fresh undo unit.
    history.mark_saved();
    assert!(!history.is_dirty());
    let v4 = history.record(
        vec![edit(3, 3, "d")],
        vec![edit(3, 4, "")],
        None,
        None,
        t0 + Duration::from_millis(200) + DEFAULT_MERGE_WINDOW + Duration::from_millis(20),
    );
    assert!(v4 > v3);
    assert_eq!(history.undo_len(), 3);
    assert!(history.is_dirty());

    let step = history.undo().unwrap_or_else(|| panic!("expected undo step"));
    assert_eq!(step.version, v3);
    assert!(!step.is_dirty);
}

#[test]
fn nested_groups_fold_edits_into_single_unit_and_seal_on_exit() {
    let mut history = GroupedHistory::default();
    let t0 = Instant::now();
    history.begin_group();
    history.record(vec![edit(0, 0, "h")], vec![edit(0, 1, "")], None, None, t0);
    history.begin_group();
    history.record(
        vec![edit(1, 1, "i")],
        vec![edit(1, 2, "")],
        None,
        None,
        t0 + Duration::from_secs(5),
    );
    history.end_group();
    history.end_group();
    assert_eq!(history.undo_len(), 1);

    // After closing outer group, immediate edit starts a fresh undo unit.
    history.record(vec![edit(2, 2, "!")], vec![edit(2, 3, "")], None, None, t0);
    assert_eq!(history.undo_len(), 2);
}

#[test]
fn byte_budget_evicts_oldest_while_keeping_latest_and_invalidates_saved_version() {
    let mut history = GroupedHistory::new(Duration::ZERO, 128);
    let t0 = Instant::now();
    let big = "x".repeat(96);
    history.record(vec![edit(0, 0, &big)], vec![edit(0, 96, "")], None, None, t0);
    history.record(
        vec![edit(96, 96, &big)],
        vec![edit(96, 192, "")],
        None,
        None,
        t0 + Duration::from_secs(1),
    );
    assert_eq!(history.undo_len(), 1, "oldest entry must be evicted");
    assert_eq!(history.saved_version(), None, "evicted baseline invalidates saved_version");
    assert!(history.is_dirty());
    const { assert!(MAX_UNDO_BYTES == 64 * 1024 * 1024); }
}

#[test]
fn provisional_rollback_restores_undo_redo_and_dirty_state() {
    let mut history = GroupedHistory::default();
    let t0 = Instant::now();
    history.record(vec![edit(0, 0, "a")], vec![edit(0, 1, "")], None, None, t0);
    let _ = history.undo();
    assert_eq!(history.redo_len(), 1);
    assert!(!history.is_dirty());

    history.begin_provisional();
    history.record(vec![edit(0, 0, "p")], vec![edit(0, 1, "")], None, None, t0);
    assert!(history.is_dirty());
    assert_eq!(history.undo_len(), 1);

    let rollback = history.rollback_provisional();
    assert_eq!(rollback.len(), 1);
    assert_eq!(history.undo_len(), 0);
    assert_eq!(history.redo_len(), 1);
    assert!(!history.is_dirty());
}
