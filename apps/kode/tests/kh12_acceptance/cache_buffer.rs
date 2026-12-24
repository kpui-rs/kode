// @author kongweiguang
#![deny(unsafe_code)]

//! Large-document open, sparse-cache, 64-bit coordinate, and piece-tree checks.

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

use kode_buffer::buffer::piece_table::PieceTable;
use kode_buffer::{ByteOffset, PieceSummary, TextBuffer};
use kode_editor::syntax::{FastLexer, HighlightCache};

use super::{Metric, TempDir, must};

const GIB: u64 = 1024 * 1024 * 1024;
const D1_LINES_PER_LANGUAGE: usize = 50_000;
const RANDOM_EDITS: usize = 10_000;

/// Runs D1 through D5 with compact CI data while retaining the large logical byte coordinates.
pub(super) fn run() -> Vec<Metric> {
    let mut metrics = vec![
        d1_open_and_sparse_highlight(),
        d2_bounded_descriptor_open(),
        d3_random_piece_edits(),
        d4_sixteen_gib_coordinates(),
    ];
    metrics.extend(d5_five_gib_single_line());
    metrics
}

/// Opens 100,000 total Rust and `TypeScript` lines and checks peak sparse-cache residency.
fn d1_open_and_sparse_highlight() -> Metric {
    let started = Instant::now();
    let temporary = TempDir::new("d1");
    let rust_text = source_lines(D1_LINES_PER_LANGUAGE, true);
    let ts_text = source_lines(D1_LINES_PER_LANGUAGE, false);
    let rust_path = temporary.path().join("fixture.rs");
    let ts_path = temporary.path().join("fixture.ts");
    must(
        std::fs::write(&rust_path, rust_text.as_bytes()),
        "write Rust fixture",
    );
    must(
        std::fs::write(&ts_path, ts_text.as_bytes()),
        "write TypeScript fixture",
    );

    let rust_buffer = must(TextBuffer::open(&rust_path), "open Rust fixture");
    let ts_buffer = must(TextBuffer::open(&ts_path), "open TypeScript fixture");
    assert_eq!(rust_buffer.line_count(), D1_LINES_PER_LANGUAGE as u64);
    assert_eq!(ts_buffer.line_count(), D1_LINES_PER_LANGUAGE as u64);
    let rust_lexer =
        FastLexer::from_path("fixture.rs").unwrap_or_else(|| panic!("Rust lexer was not selected"));
    let ts_lexer = FastLexer::from_path("fixture.ts")
        .unwrap_or_else(|| panic!("TypeScript lexer was not selected"));
    let rust_retained = {
        let mut rust_cache = HighlightCache::new();
        must(
            rust_cache.full_relex(&rust_buffer, &rust_lexer),
            "lex Rust fixture",
        );
        let retained = rust_cache.memory_stats().total_bytes;
        assert!(retained <= kode_editor::syntax::MAX_HIGHLIGHT_CACHE_BYTES);
        assert_eq!(rust_cache.revision(), Some(rust_buffer.revision()));
        retained
    };

    let mut ts_cache = HighlightCache::new();
    must(
        ts_cache.full_relex(&ts_buffer, &ts_lexer),
        "lex TypeScript fixture",
    );
    let ts_retained = ts_cache.memory_stats().total_bytes;
    assert!(ts_retained <= kode_editor::syntax::MAX_HIGHLIGHT_CACHE_BYTES);
    assert_eq!(ts_cache.revision(), Some(ts_buffer.revision()));
    let retained = rust_retained.max(ts_retained);
    assert!(retained <= kode_editor::syntax::MAX_HIGHLIGHT_CACHE_BYTES);
    Metric::new(
        "D1 100k Rust and TypeScript lines",
        "peak_highlight_cache_bytes",
        started,
        rust_text.len().saturating_add(ts_text.len()) as u64,
        retained as u64,
        rust_buffer.line_count() + ts_buffer.line_count(),
    )
}

/// Creates line-dense source text without a trailing empty logical line.
fn source_lines(count: usize, rust: bool) -> String {
    let mut text = String::with_capacity(count.saturating_mul(48));
    for index in 0..count {
        if index > 0 {
            text.push('\n');
        }
        if rust {
            let _ = write!(text, "pub fn row_{index}() -> u64 {{ {index} }}");
        } else {
            let _ = write!(
                text,
                "export function row_{index}(): number {{ return {index}; }}"
            );
        }
    }
    text
}

/// Opens a sparse 64 MiB file and verifies that no document-wide index work ran at open.
fn d2_bounded_descriptor_open() -> Metric {
    let started = Instant::now();
    let temporary = TempDir::new("d2");
    let path = temporary.path().join("sparse-large.txt");
    let logical_bytes = 64 * 1024 * 1024_u64;
    let mut file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("create sparse descriptor fixture: {error}"));
    must(
        file.set_len(logical_bytes),
        "extend sparse descriptor fixture",
    );
    let sample = vec![b'a'; 64 * 1024 + 4];
    must(file.write_all(&sample), "write descriptor detection prefix");
    drop(file);

    let buffer = must(TextBuffer::open(&path), "open sparse descriptor fixture");
    let progress = buffer.index_progress();
    assert_eq!(buffer.len(), logical_bytes);
    assert_eq!(progress.indexed_total_bytes(), logical_bytes);
    assert_eq!(progress.indexed_prefix_bytes(), 0);
    assert!(!progress.is_complete());
    Metric::new(
        "D2 bounded 64 MiB descriptor open",
        "indexed_prefix_bytes_after_open",
        started,
        logical_bytes,
        progress.indexed_prefix_bytes(),
        1,
    )
}

/// Applies deterministic ASCII edits against both the piece tree and a flat reference string.
fn d3_random_piece_edits() -> Metric {
    let started = Instant::now();
    let mut expected = "abcd0123".repeat(512);
    let initial_bytes = expected.len() as u64;
    let mut table = must(
        PieceTable::from_text(&expected),
        "create piece-tree fixture",
    );
    let mut state = 0x6d2b_79f5_u32;
    for edit_index in 0..RANDOM_EDITS {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let start = (state as usize) % (expected.len() + 1);
        state = state.rotate_left(9).wrapping_add(0x9e37_79b9);
        let shape = edit_index % 4;
        let requested_remove = match shape {
            0 | 3 => 1,
            1 => 0,
            _ => 2,
        };
        let end = start + requested_remove.min(expected.len() - start);
        let inserted = match shape {
            0 => "x",
            1 => "yz",
            2 => "q",
            _ => "",
        };
        let removed = expected[start..end].to_owned();
        let actual_removed = must(
            table.replace(ByteOffset(start as u64), ByteOffset(end as u64), inserted),
            "replace piece-tree range",
        );
        assert_eq!(
            actual_removed, removed,
            "removed text diverged at edit {edit_index}"
        );
        expected.replace_range(start..end, inserted);
        if edit_index % 257 == 0 {
            assert_eq!(
                must(table.read_text(), "read piece-tree reference checkpoint"),
                expected,
                "piece-tree text diverged at edit {edit_index}"
            );
        }
    }
    assert_eq!(
        must(table.read_text(), "read final piece-tree text"),
        expected
    );
    Metric::new(
        "D3 10k deterministic piece-tree edits",
        "final_piece_tree_bytes",
        started,
        initial_bytes,
        table.len(),
        RANDOM_EDITS as u64,
    )
}

/// Checks byte-range reads and line-width arithmetic beyond 4 GiB in a sparse 16 GiB document.
fn d4_sixteen_gib_coordinates() -> Metric {
    let started = Instant::now();
    let logical_bytes = 16 * GIB;
    let temporary = TempDir::new("d4");
    let buffer = open_sparse_buffer(temporary.path().join("sixteen-gib.txt"), logical_bytes);
    let tail = must(
        buffer.read_range(ByteOffset(logical_bytes - 4), ByteOffset(logical_bytes)),
        "read 16 GiB tail coordinates",
    );
    assert_eq!(tail.len(), 4);
    let document = kode_editor::EditorDocument::from_buffer(buffer, "sixteen-gib.txt");
    assert_eq!(document.byte_len(), logical_bytes);
    assert_eq!(document.line_count(), 1);
    assert_eq!(
        PieceSummary::newline_free_ascii(logical_bytes).max_line_bytes(),
        logical_bytes
    );
    Metric::new(
        "D4 16 GiB sparse source coordinates",
        "logical_source_bytes",
        started,
        logical_bytes,
        document.byte_len(),
        1,
    )
}

/// Verifies the exact 5 GiB single-line width and last-page Hex coordinates remain 64-bit.
fn d5_five_gib_single_line() -> Vec<Metric> {
    let started = Instant::now();
    let logical_bytes = 5 * GIB;
    let temporary = TempDir::new("d5");
    let buffer = open_sparse_buffer(temporary.path().join("five-gib-line.txt"), logical_bytes);
    let document = kode_editor::EditorDocument::from_buffer(buffer, "five-gib-line.txt");
    assert_eq!(document.byte_len(), logical_bytes);
    assert_eq!(document.line_count(), 1);
    let summary = PieceSummary::newline_free_ascii(logical_bytes);
    assert!(summary.is_complete());
    assert_eq!(summary.max_line_bytes(), logical_bytes);
    assert_eq!(summary.first_line_bytes(), logical_bytes);

    let hex_started = Instant::now();
    let mut hex_source = kode_preview::SparseHexSource::new(logical_bytes, b'a');
    must(
        hex_source.write_at(logical_bytes - 2, b"YZ"),
        "write sparse Hex tail bytes",
    );
    let viewer = must(
        kode_preview::HexViewer::new(Arc::new(hex_source)),
        "create 5 GiB Hex viewer",
    );
    let page_index = (logical_bytes - 1) / kode_preview::HEX_PAGE_BYTES as u64;
    let page = must(viewer.read_page(page_index), "read last 5 GiB Hex page")
        .unwrap_or_else(|| panic!("last 5 GiB Hex page was unavailable"));
    assert_eq!(
        page.offset(),
        page_index * kode_preview::HEX_PAGE_BYTES as u64
    );
    assert_eq!(&page.bytes()[page.bytes().len() - 2..], b"YZ");
    vec![
        Metric::new(
            "D5 5 GiB single-line width",
            "max_line_bytes_u64",
            started,
            logical_bytes,
            summary.max_line_bytes(),
            1,
        ),
        Metric::new(
            "D5 5 GiB Hex tail-page offset",
            "last_page_offset_bytes",
            hex_started,
            logical_bytes,
            page.offset(),
            page.bytes().len() as u64,
        ),
    ]
}

/// Opens one sparse file without materializing its logical contents.
fn open_sparse_buffer(path: std::path::PathBuf, logical_bytes: u64) -> TextBuffer {
    let mut file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("create large sparse file: {error}"));
    must(file.set_len(logical_bytes), "set large sparse file length");
    let prefix = vec![b'a'; 64 * 1024 + 4];
    must(
        file.write_all(&prefix),
        "write large sparse file detection prefix",
    );
    drop(file);
    must(TextBuffer::open(&path), "open large sparse file")
}
