// @author kongweiguang
#![deny(unsafe_code)]

//! Regression and deterministic property tests for normalized history transactions.

use std::path::PathBuf;
use std::time::Duration;

use super::{Edit, EditTransaction, UndoTree};
use crate::{
    BufferError, ByteOffset, DocumentRevision, HistoryStateId, SaveOutcome, SavePhase, TextBuffer,
};

fn text(buffer: &TextBuffer) -> String {
    buffer.read_text().unwrap_or_else(|error| panic!("{error}"))
}

fn insert(at: u64, value: &str) -> Edit {
    Edit::new(ByteOffset(at), ByteOffset(at), value)
}

fn delete(start: u64, end: u64) -> Edit {
    Edit::new(ByteOffset(start), ByteOffset(end), "")
}

fn apply_batch(history: &mut UndoTree, buffer: &mut TextBuffer, edits: Vec<Edit>) {
    let transaction = EditTransaction::new(buffer.revision(), edits, None, None);
    history
        .apply(buffer, transaction)
        .unwrap_or_else(|error| panic!("{error}"));
}

fn apply_isolated(history: &mut UndoTree, buffer: &mut TextBuffer, edits: Vec<Edit>) {
    history.break_coalescing();
    apply_batch(history, buffer, edits);
}

fn apply_direct(buffer: &mut TextBuffer, edits: Vec<Edit>) -> Vec<Edit> {
    let transaction = EditTransaction::new(buffer.revision(), edits, None, None);
    buffer
        .apply_transaction(&transaction)
        .unwrap_or_else(|error| panic!("{error}"))
}

fn undo_direct(buffer: &mut TextBuffer, inverse: Vec<Edit>) {
    let transaction = EditTransaction::new(buffer.revision(), inverse, None, None);
    let _ = buffer
        .apply_transaction(&transaction)
        .unwrap_or_else(|error| panic!("{error}"));
}

fn assert_undo(history: &mut UndoTree, buffer: &mut TextBuffer) {
    assert!(
        history
            .undo(buffer)
            .unwrap_or_else(|error| panic!("{error}"))
    );
}

fn assert_redo(history: &mut UndoTree, buffer: &mut TextBuffer) {
    assert!(
        history
            .redo(buffer)
            .unwrap_or_else(|error| panic!("{error}"))
    );
}

fn temp_path() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("kode-b4-{}-{serial}.txt", std::process::id()))
}

#[test]
fn adjacent_deletions_normalize_and_round_trip_exactly() {
    let mut buffer = TextBuffer::new("abc").unwrap_or_else(|error| panic!("{error}"));
    let inverse = apply_direct(&mut buffer, vec![delete(1, 2), delete(0, 1)]);
    assert_eq!(text(&buffer), "c");
    assert_eq!(inverse.len(), 1);
    assert_eq!(inverse[0].start(), ByteOffset(0));
    assert_eq!(inverse[0].end(), ByteOffset(0));
    assert_eq!(inverse[0].replacement(), "ab");
    undo_direct(&mut buffer, inverse);
    assert_eq!(text(&buffer), "abc");

    let mut buffer = TextBuffer::new("abcd").unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    apply_isolated(
        &mut history,
        &mut buffer,
        vec![delete(0, 1), delete(1, 2), delete(2, 3)],
    );
    assert_eq!(text(&buffer), "d");
    assert_undo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), "abcd");
    assert_redo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), "d");
    assert_undo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), "abcd");
}

#[test]
fn adjacent_multibyte_deletions_never_split_codepoints() {
    let original = "a你好🦀b";
    let mut buffer = TextBuffer::new(original).unwrap_or_else(|error| panic!("{error}"));
    let inverse = apply_direct(&mut buffer, vec![delete(1, 4), delete(4, 7), delete(7, 11)]);
    assert_eq!(text(&buffer), "ab");
    assert_eq!(inverse.len(), 1);
    assert_eq!(inverse[0].start(), ByteOffset(1));
    assert_eq!(inverse[0].end(), ByteOffset(1));
    assert_eq!(inverse[0].replacement(), "你好🦀");
    undo_direct(&mut buffer, inverse);
    assert_eq!(text(&buffer), original);
}

#[test]
fn mixed_insert_delete_replace_batch_normalizes_shared_offsets() {
    let mut buffer = TextBuffer::new("abcd").unwrap_or_else(|error| panic!("{error}"));
    let inverse = apply_direct(
        &mut buffer,
        vec![
            delete(0, 1),
            insert(1, "X"),
            Edit::new(ByteOffset(2), ByteOffset(4), "Y"),
        ],
    );
    assert_eq!(text(&buffer), "XbY");
    assert_eq!(inverse.len(), 2);
    assert_eq!(inverse[0].start(), ByteOffset(0));
    assert_eq!(inverse[0].end(), ByteOffset(1));
    assert_eq!(inverse[0].replacement(), "a");
    assert_eq!(inverse[1].start(), ByteOffset(2));
    assert_eq!(inverse[1].end(), ByteOffset(3));
    assert_eq!(inverse[1].replacement(), "cd");
    undo_direct(&mut buffer, inverse);
    assert_eq!(text(&buffer), "abcd");
}

#[test]
fn savepoint_state_survives_undo_redo_and_pruned_redo_branch() {
    let mut buffer = TextBuffer::new("ab").unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    let saved = buffer.mark_saved_current();
    assert_eq!(saved.raw(), 1);
    assert_eq!(HistoryStateId::new(u64::MAX).next(), None);
    assert!(!buffer.is_dirty());

    apply_isolated(&mut history, &mut buffer, vec![insert(2, "x")]);
    let edited = buffer.history_state_id();
    assert_ne!(edited, saved);
    assert!(buffer.is_dirty());
    assert_undo(&mut history, &mut buffer);
    assert_eq!(buffer.history_state_id(), saved);
    assert!(!buffer.is_dirty());
    assert_redo(&mut history, &mut buffer);
    assert_eq!(buffer.history_state_id(), edited);
    assert!(buffer.is_dirty());
    assert_undo(&mut history, &mut buffer);
    assert!(!buffer.is_dirty());

    apply_isolated(&mut history, &mut buffer, vec![insert(2, "y")]);
    let branched = buffer.history_state_id();
    assert_ne!(branched, saved);
    assert_ne!(branched, edited);
    assert!(buffer.is_dirty());
    assert!(
        !history
            .redo(&mut buffer)
            .unwrap_or_else(|error| panic!("{error}"))
    );
    assert_undo(&mut history, &mut buffer);
    assert_eq!(buffer.history_state_id(), saved);
    assert!(!buffer.is_dirty());
    assert_eq!(text(&buffer), "ab");
}

#[test]
fn file_savepoint_uses_history_state_instead_of_monotonic_revision() {
    let path = temp_path();
    std::fs::write(&path, b"ab").unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    let saved = buffer.history_state_id();
    assert!(matches!(buffer.save(), Ok(SaveOutcome::Committed { .. })));

    apply_isolated(&mut history, &mut buffer, vec![insert(2, "x")]);
    assert!(buffer.is_dirty());
    assert_undo(&mut history, &mut buffer);
    assert_eq!(buffer.history_state_id(), saved);
    assert!(!buffer.is_dirty());
    assert_redo(&mut history, &mut buffer);
    assert!(buffer.is_dirty());
    assert_undo(&mut history, &mut buffer);
    assert!(!buffer.is_dirty());

    apply_isolated(&mut history, &mut buffer, vec![insert(2, "y")]);
    let branched = buffer.history_state_id();
    assert_ne!(branched, saved);
    assert_undo(&mut history, &mut buffer);
    assert_eq!(buffer.history_state_id(), saved);
    assert!(!buffer.is_dirty());

    let journal = buffer
        .recovery_path()
        .unwrap_or_default()
        .unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(journal);
}

#[test]
fn savepoint_and_explicit_barriers_stop_typing_coalescing() {
    let mut buffer = TextBuffer::new("").unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    history.set_coalescing_window(Duration::from_secs(60));
    apply_batch(&mut history, &mut buffer, vec![insert(0, "a")]);
    let saved = buffer.mark_saved_current();
    apply_batch(&mut history, &mut buffer, vec![insert(1, "b")]);
    assert_eq!(history.undo_depth(), 2);
    assert_undo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), "a");
    assert_eq!(buffer.history_state_id(), saved);
    assert!(!buffer.is_dirty());
    assert_undo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), "");
    assert!(buffer.is_dirty());

    let mut other_buffer = TextBuffer::new("").unwrap_or_else(|error| panic!("{error}"));
    let mut other = UndoTree::new();
    other.set_coalescing_window(Duration::from_secs(60));
    apply_batch(&mut other, &mut other_buffer, vec![insert(0, "a")]);
    other.break_coalescing();
    apply_batch(&mut other, &mut other_buffer, vec![insert(1, "b")]);
    assert_eq!(other.undo_depth(), 2);

    let mut pinned_buffer = TextBuffer::new("").unwrap_or_else(|error| panic!("{error}"));
    let mut pinned = UndoTree::new();
    pinned.set_coalescing_window(Duration::from_secs(60));
    apply_batch(&mut pinned, &mut pinned_buffer, vec![insert(0, "a")]);
    let pinned_state = pinned_buffer.history_state_id();
    pinned.mark_saved(pinned_state);
    apply_batch(&mut pinned, &mut pinned_buffer, vec![insert(1, "b")]);
    apply_batch(&mut pinned, &mut pinned_buffer, vec![insert(2, "c")]);
    assert_eq!(pinned.saved_state(), Some(pinned_state));
    assert_eq!(pinned.undo_depth(), 2);
    assert_undo(&mut pinned, &mut pinned_buffer);
    assert_eq!(text(&pinned_buffer), "a");
    assert_eq!(pinned_buffer.history_state_id(), pinned_state);

    let mut merged_buffer = TextBuffer::new("").unwrap_or_else(|error| panic!("{error}"));
    let mut merged = UndoTree::new();
    merged.set_coalescing_window(Duration::from_secs(60));
    apply_batch(&mut merged, &mut merged_buffer, vec![insert(0, "a")]);
    apply_batch(&mut merged, &mut merged_buffer, vec![insert(1, "b")]);
    assert_eq!(merged.undo_depth(), 1);
    assert_undo(&mut merged, &mut merged_buffer);
    assert_eq!(text(&merged_buffer), "");
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    text: String,
    revision: DocumentRevision,
    state: HistoryStateId,
    saved: Option<HistoryStateId>,
    dirty: bool,
    undo: usize,
    redo: usize,
}

fn snapshot(buffer: &TextBuffer, history: &UndoTree) -> Snapshot {
    Snapshot {
        text: text(buffer),
        revision: buffer.revision(),
        state: buffer.history_state_id(),
        saved: buffer.saved_history_state_id(),
        dirty: buffer.is_dirty(),
        undo: history.undo_depth(),
        redo: history.redo_depth(),
    }
}

#[test]
fn failed_undo_has_zero_side_effects() {
    let mut buffer = TextBuffer::new("").unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    apply_isolated(&mut history, &mut buffer, vec![insert(0, "🦀")]);
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(4), "x")
        .unwrap_or_else(|error| panic!("{error}"));
    let before = snapshot(&buffer, &history);
    assert!(matches!(
        history.undo(&mut buffer),
        Err(BufferError::SelectionOutOfBounds { .. })
    ));
    assert_eq!(snapshot(&buffer, &history), before);
}

#[test]
fn failed_redo_has_zero_side_effects() {
    let mut buffer = TextBuffer::new("abc").unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    apply_isolated(&mut history, &mut buffer, vec![insert(3, "Z")]);
    assert_undo(&mut history, &mut buffer);
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(3), "x")
        .unwrap_or_else(|error| panic!("{error}"));
    let before = snapshot(&buffer, &history);
    assert!(matches!(
        history.redo(&mut buffer),
        Err(BufferError::SelectionOutOfBounds { .. })
    ));
    assert_eq!(snapshot(&buffer, &history), before);
}

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }

    fn below(&mut self, upper: usize) -> usize {
        assert!(upper > 0);
        (self.next() % upper as u64) as usize
    }
}

const PIECES: [&str; 7] = ["a", "Z", "你", "好", "🦀", "λ", "\n"];

fn random_piece(random: &mut XorShift64) -> &'static str {
    PIECES[random.below(PIECES.len())]
}

fn random_base(random: &mut XorShift64) -> String {
    let mut base = String::new();
    for _ in 0..8 + random.below(13) {
        base.push_str(random_piece(random));
    }
    base
}

fn boundaries(text: &str) -> Vec<usize> {
    text.char_indices()
        .map(|(at, _)| at)
        .chain(std::iter::once(text.len()))
        .collect()
}

fn random_replacement(random: &mut XorShift64) -> String {
    match random.below(5) {
        0 => String::new(),
        1 => String::from("Q"),
        2 => String::from("你好"),
        3 => String::from("🦀"),
        _ => String::from(random_piece(random)),
    }
}

fn random_edits(random: &mut XorShift64, bounds: &[usize]) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut cursor = 0_usize;
    let target = 2 + random.below(3);
    while edits.len() < target && cursor < bounds.len() {
        cursor += random.below(2);
        if cursor >= bounds.len() {
            break;
        }
        let start = cursor;
        let span = random.below((bounds.len() - 1 - start).min(3) + 1);
        let end = start + span;
        edits.push(Edit::new(
            ByteOffset(bounds[start] as u64),
            ByteOffset(bounds[end] as u64),
            random_replacement(random),
        ));
        cursor = end + usize::from(span == 0);
    }
    edits
}

fn adjacent_deletions(random: &mut XorShift64, bounds: &[usize]) -> Vec<Edit> {
    let start = random.below(bounds.len() - 3);
    (0..3)
        .map(|offset| {
            delete(
                bounds[start + offset] as u64,
                bounds[start + offset + 1] as u64,
            )
        })
        .collect()
}

fn expected_text(base: &str, edits: &[Edit]) -> String {
    let mut expected = String::from(base);
    for edit in edits.iter().rev() {
        expected.replace_range(
            edit.start().0 as usize..edit.end().0 as usize,
            edit.replacement(),
        );
    }
    expected
}

fn check_case(base: &str, edits: Vec<Edit>, iteration: usize) {
    let expected = expected_text(base, &edits);
    let mut direct = TextBuffer::new(base).unwrap_or_else(|error| panic!("{error}"));
    let inverse = apply_direct(&mut direct, edits.clone());
    assert_eq!(text(&direct), expected, "forward case {iteration}");
    undo_direct(&mut direct, inverse);
    assert_eq!(text(&direct), base, "inverse case {iteration}");

    let mut buffer = TextBuffer::new(base).unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    let initial = buffer.history_state_id();
    apply_isolated(&mut history, &mut buffer, edits);
    let edited = buffer.history_state_id();
    assert_ne!(edited, initial);
    assert_eq!(text(&buffer), expected, "history forward {iteration}");
    assert_undo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), base, "history undo {iteration}");
    assert_redo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), expected, "history redo {iteration}");
    assert_undo(&mut history, &mut buffer);
    assert_eq!(text(&buffer), base, "history final undo {iteration}");
}

#[test]
fn seeded_property_batches_round_trip_inverse_and_history() {
    let mut random = XorShift64(0x4d59_5df4_d0f3_3173);
    for iteration in 0..600 {
        let base = random_base(&mut random);
        let bounds = boundaries(&base);
        let edits = if iteration % 5 == 0 {
            adjacent_deletions(&mut random, &bounds)
        } else {
            random_edits(&mut random, &bounds)
        };
        assert!(edits.len() >= 2, "case {iteration} needs multiple edits");
        check_case(&base, edits, iteration);
    }
}

#[test]
fn all_five_save_outcome_variants_remain_exhaustively_matchable() {
    let outcomes = [
        SaveOutcome::Committed {
            revision: DocumentRevision::INITIAL,
        },
        SaveOutcome::CommittedRemapPending {
            revision: DocumentRevision::INITIAL,
            path: PathBuf::new(),
        },
        SaveOutcome::CommittedDurabilityUncertain {
            saved_revision: DocumentRevision::INITIAL,
            current_revision: DocumentRevision::INITIAL,
            dirty: false,
        },
        SaveOutcome::Aborted {
            phase: SavePhase::Idle,
            error: BufferError::IoFailure,
        },
        SaveOutcome::RecoveryRequired {
            revision: DocumentRevision::INITIAL,
            path: PathBuf::new(),
        },
    ];
    let labels: Vec<&str> = outcomes
        .iter()
        .map(|outcome| match outcome {
            SaveOutcome::Committed { .. } => "Committed",
            SaveOutcome::CommittedRemapPending { .. } => "CommittedRemapPending",
            SaveOutcome::CommittedDurabilityUncertain { .. } => "CommittedDurabilityUncertain",
            SaveOutcome::Aborted { .. } => "Aborted",
            SaveOutcome::RecoveryRequired { .. } => "RecoveryRequired",
        })
        .collect();
    assert_eq!(labels.len(), 5);
}
