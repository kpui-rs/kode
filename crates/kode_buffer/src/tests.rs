// @author kongweiguang

//! Regression coverage for large offsets, edit ordering, persistence, and recovery.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::buffer::mmap_paged::{BackingSource, SparseAsciiSource};
use crate::buffer::piece_table::{LinePosition, PieceTable};
use crate::{
    BufferError, BufferStrategy, ByteOffset, CursorSelection, PieceSummary, SearchDirection,
    SearchMatch, SearchQuery, SelectionSet, TextBuffer, UndoTree,
};

#[path = "tests/encoding_undo_tests.rs"]
mod encoding_undo_tests;
#[path = "tests/edit_tests.rs"]
mod edit_tests;
#[path = "tests/fuzz_rope.rs"]
mod fuzz_rope;
#[path = "tests/persistence_tests.rs"]
mod persistence_tests;
#[path = "tests/bounded_mmap_wal_tests.rs"]
mod bounded_mmap_wal_tests;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);
const MIB: u64 = 1024 * 1024;

pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    pub(crate) fn new() -> Self {
        Self::named("buffer")
    }

    pub(crate) fn named(label: &str) -> Self {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-buf-{label}-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("{error}"));
        Self(path)
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn write_ascii(path: &Path, length: u64) {
    let mut file = File::create(path).unwrap_or_else(|error| panic!("{error}"));
    let block = vec![b'a'; 64 * 1024];
    let mut remaining = length;
    while remaining > 0 {
        let count = remaining.min(block.len() as u64) as usize;
        file.write_all(&block[..count])
            .unwrap_or_else(|error| panic!("{error}"));
        remaining -= count as u64;
    }
}

fn next_random(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

#[test]
fn real_files_select_strategy_at_exact_32_mib_and_open_within_budget() {
    let directory = TempDir::new();
    let small_path = directory.file("below-threshold.txt");
    let large_path = directory.file("at-threshold.txt");
    write_ascii(&small_path, 32 * MIB - 1);
    write_ascii(&large_path, 32 * MIB);

    let started = Instant::now();
    let small = TextBuffer::open(&small_path).unwrap_or_else(|error| panic!("{error}"));
    let small_open = started.elapsed();
    assert_eq!(small.strategy(), BufferStrategy::InMemoryPieceTable);
    assert_eq!(small.len(), 32 * MIB - 1);

    let started = Instant::now();
    let large = TextBuffer::open(&large_path).unwrap_or_else(|error| panic!("{error}"));
    let large_open = started.elapsed();
    assert_eq!(large.strategy(), BufferStrategy::PagedReadOnlyMmap);
    assert_eq!(large.len(), 32 * MIB);
    assert_eq!(
        large
            .read_range(ByteOffset(32 * MIB - 4), ByteOffset(32 * MIB))
            .unwrap_or_default(),
        b"aaaa"
    );
    assert!(small_open < Duration::from_secs(10));
    assert!(large_open < Duration::from_secs(10));
}

#[test]
fn synthetic_five_gib_source_keeps_offsets_and_line_widths_in_u64() {
    let length = 5 * 1024 * MIB + 31;
    let line_feed = 5 * 1024 * MIB - 7;
    let source: std::sync::Arc<dyn BackingSource> = std::sync::Arc::new(
        SparseAsciiSource::new(length, vec![line_feed]).unwrap_or_else(|error| panic!("{error}")),
    );
    let table = PieceTable::from_source(source).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(table.len(), length);
    assert_eq!(table.summary().max_line_bytes(), line_feed);
    assert!(table.summary().max_line_bytes() > u64::from(u32::MAX));
    assert_eq!(
        table.line_to_offset(1).unwrap_or_default(),
        ByteOffset(line_feed + 1)
    );
    let line_zero = table
        .offset_to_line_col(ByteOffset(line_feed - 1))
        .unwrap_or_default();
    assert_eq!(
        line_zero,
        LinePosition {
            line: 0,
            byte_column: line_feed - 1,
            utf16_column: line_feed - 1
        }
    );
    assert_eq!(
        table
            .line_utf16_to_offset(0, u64::from(u32::MAX) + 19)
            .unwrap_or_default(),
        ByteOffset(u64::from(u32::MAX) + 19),
    );
    let selection = SelectionSet::new(
        crate::DocumentRevision::INITIAL,
        vec![CursorSelection::caret(ByteOffset(5 * 1024 * MIB + 3))],
        &table,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        selection.selections()[0].head(),
        ByteOffset(5 * 1024 * MIB + 3)
    );
}

#[test]
fn crlf_counts_once_across_piece_and_4k_checkpoint_boundaries() {
    let text = format!("{}\r\nz", "a".repeat(4095));
    let table = PieceTable::from_text(&text).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(table.summary(), PieceSummary::from_utf8(&text));
    assert_eq!(table.summary().line_breaks(), 1);
    assert_eq!(table.summary().first_line_bytes(), 4095);
    assert_eq!(
        table.line_to_offset(1).unwrap_or_default(),
        ByteOffset(4097)
    );
    assert_eq!(
        table.line_utf16_to_offset(0, 9000).unwrap_or_default(),
        ByteOffset(4095)
    );
    assert_eq!(
        table
            .offset_to_line_col(ByteOffset(4096))
            .unwrap_or_default(),
        LinePosition {
            line: 0,
            byte_column: 4095,
            utf16_column: 4095
        }
    );
    assert_eq!(
        table
            .offset_to_line_col(ByteOffset(4097))
            .unwrap_or_default(),
        LinePosition {
            line: 1,
            byte_column: 0,
            utf16_column: 0
        }
    );

    let mut split =
        PieceTable::from_text("left\rX\nright").unwrap_or_else(|error| panic!("{error}"));
    split
        .replace(ByteOffset(5), ByteOffset(6), "")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(split.read_text().unwrap_or_default(), "left\r\nright");
    assert_eq!(split.summary().line_breaks(), 1);
    split
        .replace(ByteOffset(6), ByteOffset(6), "new")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(split.line_to_offset(1).unwrap_or_default(), ByteOffset(6));
    assert_eq!(split.read_text().unwrap_or_default(), "left\r\nnewright");
}

#[test]
fn search_directions_cancellation_staleness_and_replace_history_work() {
    let mut buffer = TextBuffer::new("Alpha abc axc AbC").unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    let insensitive = SearchQuery::Literal {
        needle: "abc".to_owned(),
        case_sensitive: false,
    };
    let matches = insensitive
        .find_all(&buffer, revision, &crate::CancelToken::new())
        .unwrap_or_default();
    assert_eq!(matches.len(), 2);
    assert_eq!(
        insensitive
            .find(
                &buffer,
                revision,
                ByteOffset::ZERO,
                SearchDirection::Forward,
                &crate::CancelToken::new()
            )
            .unwrap_or_default()
            .map(SearchMatch::start),
        Some(ByteOffset(6))
    );
    assert_eq!(
        insensitive
            .find(
                &buffer,
                revision,
                ByteOffset(buffer.len()),
                SearchDirection::Backward,
                &crate::CancelToken::new()
            )
            .unwrap_or_default()
            .map(SearchMatch::start),
        Some(ByteOffset(14))
    );
    let sensitive = SearchQuery::Literal {
        needle: "abc".to_owned(),
        case_sensitive: true,
    };
    assert_eq!(
        sensitive
            .find_all(&buffer, revision, &crate::CancelToken::new())
            .unwrap_or_default()
            .len(),
        1
    );
    let regex = SearchQuery::Regex {
        pattern: "a.c".to_owned(),
        case_sensitive: true,
    };
    assert_eq!(
        regex
            .find_all(&buffer, revision, &crate::CancelToken::new())
            .unwrap_or_default()
            .len(),
        2
    );

    let cancelled = crate::CancelToken::new();
    cancelled.cancel();
    assert_eq!(
        insensitive.find_all(&buffer, revision, &cancelled),
        Err(BufferError::Cancelled)
    );
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(0), "z")
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        insensitive.find_all(&buffer, revision, &crate::CancelToken::new()),
        Err(BufferError::StaleRevision { .. })
    ));
}

#[test]
fn literal_and_regex_search_match_across_streamed_window_boundaries() {
    let crossing_text = format!("{}b🦀c", "a".repeat(65_534));
    let crossing = TextBuffer::new(&crossing_text).unwrap_or_else(|error| panic!("{error}"));
    let crossing_revision = crossing.revision();
    assert_eq!(
        crossing
            .read_range(ByteOffset(65_534), ByteOffset(65_540))
            .unwrap_or_default(),
        "b🦀c".as_bytes()
    );
    let crossing_literal = SearchQuery::Literal {
        needle: "B🦀C".to_owned(),
        case_sensitive: false,
    };
    assert_eq!(
        crossing_literal
            .find_all(&crossing, crossing_revision, &crate::CancelToken::new())
            .unwrap_or_default()
            .first()
            .map(|found| found.start()),
        Some(ByteOffset(65_534))
    );
    let crossing_exact = SearchQuery::Literal {
        needle: "b🦀c".to_owned(),
        case_sensitive: true,
    };
    assert_eq!(
        crossing_exact
            .find_all(&crossing, crossing_revision, &crate::CancelToken::new())
            .unwrap_or_default()
            .first()
            .map(|found| found.start()),
        Some(ByteOffset(65_534))
    );
    let crossing_regex = SearchQuery::Regex {
        pattern: "b.c".to_owned(),
        case_sensitive: true,
    };
    assert_eq!(
        crossing_regex
            .find_all(&crossing, crossing_revision, &crate::CancelToken::new())
            .unwrap_or_default()
            .first()
            .map(|found| found.start()),
        Some(ByteOffset(65_534))
    );
}

#[test]
fn batch_replace_is_one_undoable_history_entry() {
    let mut buffer = TextBuffer::new("one one one").unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    let query = SearchQuery::Literal {
        needle: "one".to_owned(),
        case_sensitive: true,
    };
    let found = query
        .find_all(&buffer, revision, &crate::CancelToken::new())
        .unwrap_or_default();
    let mut history = UndoTree::new();
    query
        .replace_all_with_history(&mut buffer, &mut history, &found, "two")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(buffer.read_text().unwrap_or_default(), "two two two");
    assert!(history.undo(&mut buffer).unwrap_or(false));
    assert_eq!(buffer.read_text().unwrap_or_default(), "one one one");
    assert!(history.redo(&mut buffer).unwrap_or(false));
    assert_eq!(buffer.read_text().unwrap_or_default(), "two two two");
}

#[test]
fn line_to_offset_matches_crlf_and_4k_block_seams_after_edits() {
    let mut text = String::new();
    let mut expected_starts = vec![0_u64];
    for i in 0..600 {
        let line = match i % 3 {
            0 => format!("line_{i:04}_padding_abcdefg\r\n"),
            1 => format!("line_{i:04}_padding_hijklmn\n"),
            _ => format!("line_{i:04}_padding_opqrstu\r"),
        };
        text.push_str(&line);
        expected_starts.push(text.len() as u64);
    }
    let mut table = PieceTable::from_text(&text).unwrap_or_else(|e| panic!("{e}"));
    for (line, &expected) in expected_starts.iter().enumerate() {
        assert_eq!(
            table.line_to_offset(line as u64).unwrap_or_else(|e| panic!("{e}")).0,
            expected,
            "mismatch at line {line}"
        );
    }
    // Insert a split CRLF right across piece boundaries (`\r` then `\n` in separate edits).
    let insert_at = expected_starts[5];
    let _ = table.replace(ByteOffset(insert_at), ByteOffset(insert_at), "\r");
    let _ = table.replace(ByteOffset(insert_at + 1), ByteOffset(insert_at + 1), "\n");
    let rebuilt = table.read_text().unwrap_or_else(|e| panic!("{e}"));
    let mut rebuilt_starts = vec![0_u64];
    let bytes = rebuilt.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'\r' {
            idx += 1;
            if idx < bytes.len() && bytes[idx] == b'\n' {
                idx += 1;
            }
            rebuilt_starts.push(idx as u64);
        } else if bytes[idx] == b'\n' {
            idx += 1;
            rebuilt_starts.push(idx as u64);
        } else {
            idx += 1;
        }
    }
    for (line, &expected) in rebuilt_starts.iter().enumerate() {
        assert_eq!(
            table.line_to_offset(line as u64).unwrap_or_else(|e| panic!("{e}")).0,
            expected,
            "post-edit mismatch at line {line}"
        );
    }
}

#[test]
fn line_to_offset_is_exact_on_split_pieces_with_nonzero_start() {
    let mut buffer =
        TextBuffer::new("hello hello\nworld").unwrap_or_else(|e| panic!("new failed: {e}"));
    // Inserting in the middle splits the original BackingSource so the trailing "\nworld" piece
    // has piece.start == 11 > 0.
    let tx = crate::EditTransaction::single(
        buffer.revision(),
        ByteOffset(11),
        ByteOffset(11),
        "\nhello hello",
    );
    let _ = buffer
        .apply_transaction(&tx)
        .unwrap_or_else(|e| panic!("apply failed: {e}"));
    assert_eq!(
        buffer.read_text().as_deref(),
        Ok("hello hello\nhello hello\nworld")
    );
    assert_eq!(buffer.line_count(), 3);
    assert_eq!(buffer.line_to_offset(0), Ok(ByteOffset(0)));
    assert_eq!(buffer.line_to_offset(1), Ok(ByteOffset(12)));
    assert_eq!(buffer.line_to_offset(2), Ok(ByteOffset(24)));
}
