// @author kongweiguang

//! Deterministic property fuzz tests for `TextBuffer`, `PieceTable`, and `UndoTree`.
//!
//! Uses a fixed seed and supports `KODE_FUZZ_ITERS` to scale iteration counts without flakiness.

use crate::buffer::piece_table::PieceTable;
use crate::{ByteOffset, TextBuffer, UndoTree};

const DEFAULT_SEED: u64 = 0x4B4F_4445_524F_5045;
const DEFAULT_FUZZ_ITERS: usize = 320;

const CORPUS: &[&str] = &[
    "",
    "a",
    "hello",
    "\r\n",
    "\n",
    "\r",
    "\r\nline\r\n",
    "中文测试",
    "🦀🚀",
    "👨\u{200d}👩\u{200d}👧\u{200d}👦",
    "e\u{0301}",
    "ß",
    "a\r\n中文🦀e\u{0301}\n",
    "👨\u{200d}👩\u{200d}👧\u{200d}👦\r\n",
];

struct XorShift64(u64);

impl XorShift64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        if upper_exclusive == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper_exclusive
        }
    }
}

fn fuzz_iters() -> usize {
    std::env::var("KODE_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_FUZZ_ITERS)
}

fn char_boundaries(text: &str) -> Vec<usize> {
    let mut bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    bounds.push(text.len());
    bounds
}

fn line_starts(text: &str) -> Vec<u64> {
    let mut starts = vec![0_u64];
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            i += 1;
            if i < bytes.len() && bytes[i] == b'\n' {
                i += 1;
            }
            starts.push(i as u64);
        } else if bytes[i] == b'\n' {
            i += 1;
            starts.push(i as u64);
        } else {
            i += 1;
        }
    }
    starts
}

fn assert_buffer_matches_model(buffer: &TextBuffer, table: &PieceTable, model: &str, step: usize) {
    let buf_text = buffer
        .read_text()
        .unwrap_or_else(|e| panic!("step {step}: buffer read_text failed: {e}"));
    let tbl_text = table
        .read_text()
        .unwrap_or_else(|e| panic!("step {step}: piece_table read_text failed: {e}"));
    assert_eq!(buf_text, model, "step {step}: buffer text diverged");
    assert_eq!(tbl_text, model, "step {step}: piece_table text diverged");
    assert_eq!(buffer.len(), model.len() as u64, "step {step}: len mismatch");

    let expected_starts = line_starts(model);
    assert_eq!(
        buffer.line_count(),
        expected_starts.len() as u64,
        "step {step}: line_count mismatch for {model:?}"
    );
    for (line, &start) in expected_starts.iter().enumerate() {
        let actual = buffer
            .line_to_offset(line as u64)
            .unwrap_or_else(|e| panic!("step {step}: line_to_offset({line}) failed: {e}"));
        assert_eq!(
            actual,
            ByteOffset(start),
            "step {step}: line_to_offset({line}) mismatch for {model:?}"
        );
    }

    // Verify UTF-8 and UTF-16 coordinate round-trips across every scalar boundary.
    let bounds = char_boundaries(model);
    for &b in &bounds {
        assert!(model.is_char_boundary(b));
        // Skip interior of a CRLF pair where the buffer clamps columns to the end of line content.
        if b > 0 && b < model.len() && model.as_bytes()[b - 1] == b'\r' && model.as_bytes()[b] == b'\n'
        {
            continue;
        }
        let pos = table
            .offset_to_line_col(ByteOffset(b as u64))
            .unwrap_or_else(|e| panic!("step {step}: offset_to_line_col({b}) failed: {e}"));
        let roundtrip = table
            .line_utf16_to_offset(pos.line, pos.utf16_column)
            .unwrap_or_else(|e| {
                panic!(
                    "step {step}: line_utf16_to_offset({}, {}) failed: {e}",
                    pos.line, pos.utf16_column
                )
            });
        let line_start = expected_starts[pos.line as usize] as usize;
        let line_body = &model[line_start..b];
        let expected_utf16 = line_body.encode_utf16().count() as u64;
        assert_eq!(
            pos.byte_column,
            (b - line_start) as u64,
            "step {step}: byte_column mismatch at offset {b} for {model:?}"
        );
        assert_eq!(
            pos.utf16_column, expected_utf16,
            "step {step}: utf16_column mismatch at offset {b} for {model:?}"
        );
        assert_eq!(
            roundtrip,
            ByteOffset(b as u64),
            "step {step}: UTF-16 roundtrip mismatch at offset {b} for {model:?}"
        );
    }
}

#[test]
fn fuzz_rope_edits_roundtrips_and_full_undo_redo() {
    let iters = fuzz_iters();
    let mut rng = XorShift64::new(DEFAULT_SEED);
    let initial = "alpha\r\n中文测试🦀🚀\n👨\u{200d}👩\u{200d}👧\u{200d}👦e\u{0301}\r\n";

    let mut buffer = TextBuffer::new(initial).unwrap_or_else(|e| panic!("new failed: {e}"));
    let mut table = PieceTable::from_text(initial).unwrap_or_else(|e| panic!("table failed: {e}"));
    let mut model = initial.to_owned();
    let mut history = UndoTree::new();
    let mut snapshots: Vec<String> = vec![model.clone()];
    let mut cursor_idx = 0_usize;

    for step in 0..iters {
        let op = rng.next_usize(10);
        if op == 7 && cursor_idx > 0 {
            let undone = history
                .undo(&mut buffer)
                .unwrap_or_else(|e| panic!("step {step}: undo failed: {e}"));
            assert!(undone, "step {step}: expected undo to succeed");
            cursor_idx -= 1;
            model.clone_from(&snapshots[cursor_idx]);
            table =
                PieceTable::from_text(&model).unwrap_or_else(|e| panic!("table sync failed: {e}"));
            assert_buffer_matches_model(&buffer, &table, &model, step);
            continue;
        }
        if op == 8 && cursor_idx + 1 < snapshots.len() {
            let redone = history
                .redo(&mut buffer)
                .unwrap_or_else(|e| panic!("step {step}: redo failed: {e}"));
            assert!(redone, "step {step}: expected redo to succeed");
            cursor_idx += 1;
            model.clone_from(&snapshots[cursor_idx]);
            table =
                PieceTable::from_text(&model).unwrap_or_else(|e| panic!("table sync failed: {e}"));
            assert_buffer_matches_model(&buffer, &table, &model, step);
            continue;
        }

        let bounds = char_boundaries(&model);
        let a = bounds[rng.next_usize(bounds.len())];
        let b = bounds[rng.next_usize(bounds.len())];
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let insert = match op {
            0..=2 => CORPUS[rng.next_usize(CORPUS.len())],
            3..=4 => "",
            _ => CORPUS[rng.next_usize(CORPUS.len())],
        };

        let prev_rev = buffer.revision();
        history.break_coalescing();
        let tx = crate::EditTransaction::single(
            prev_rev,
            ByteOffset(start as u64),
            ByteOffset(end as u64),
            insert,
        );
        history
            .apply(&mut buffer, tx)
            .unwrap_or_else(|e| panic!("step {step}: apply failed: {e}"));
        if buffer.revision() != prev_rev {
            table
                .replace(ByteOffset(start as u64), ByteOffset(end as u64), insert)
                .unwrap_or_else(|e| panic!("step {step}: table replace failed: {e}"));
            model.replace_range(start..end, insert);
            snapshots.truncate(cursor_idx + 1);
            snapshots.push(model.clone());
            cursor_idx += 1;
        }
        assert_buffer_matches_model(&buffer, &table, &model, step);
    }

    // Undo everything back to the exact initial bytes.
    while history
        .undo(&mut buffer)
        .unwrap_or_else(|e| panic!("final undo failed: {e}"))
    {}
    assert_eq!(
        buffer.read_text().unwrap_or_default(),
        initial,
        "full undo must restore exact initial bytes"
    );
}
