// @author kongweiguang
#![deny(unsafe_code)]

//! Sparse 10-million-row and pure editor grapheme geometry round-trip checks.

use kode_buffer::ByteOffset;
use kode_editor::{
    EditorDocument, FoldingMap, VisualProjection, byte_at_display_column, display_column_at_byte,
    snap_grapheme_boundary,
};
use std::time::Instant;

use super::{Metric, must};

const D6_LOGICAL_LINES: u64 = 10_000_000;

/// Runs the D6 sparse row projection and D8 shared grapheme geometry checks.
pub(super) fn run() -> Vec<Metric> {
    vec![
        d6_sparse_ten_million_lines(),
        d8_grapheme_geometry_round_trip(),
    ]
}

/// Builds a ten-million-line projection without allocating a line-sized prefix table.
fn d6_sparse_ten_million_lines() -> Metric {
    let started = Instant::now();
    let projection = VisualProjection::hard(FoldingMap::new(D6_LOGICAL_LINES));
    assert_eq!(projection.line_count(), D6_LOGICAL_LINES);
    assert_eq!(projection.row_count(), D6_LOGICAL_LINES);
    let last = projection
        .position(D6_LOGICAL_LINES - 1)
        .unwrap_or_else(|| panic!("last sparse virtual row was not addressable"));
    assert_eq!(last.physical_line, D6_LOGICAL_LINES - 1);
    assert_eq!(last.wrap_segment, 0);
    Metric::new(
        "D6 10M-line sparse row projection",
        "per_line_break_records_bytes",
        started,
        0,
        0,
        D6_LOGICAL_LINES,
    )
}

/// Checks CJK, a joined emoji, combining marks, and tab stops through pure geometry helpers.
fn d8_grapheme_geometry_round_trip() -> Metric {
    let started = Instant::now();
    let text = "a中e\u{301}👩\u{200d}💻\tZ";
    let document = must(
        EditorDocument::from_text("geometry.rs", text),
        "create geometry document",
    );
    let projection = must(
        VisualProjection::soft(
            &document,
            FoldingMap::new(document.line_count()),
            200.0,
            8.0,
        ),
        "create soft-wrap projection",
    );
    let boundaries = [
        (0_u64, 0_u64),
        (1, 1),
        (4, 3),
        (7, 4),
        (18, 6),
        (19, 8),
        (20, 9),
    ];

    assert_grapheme_boundary_round_trips(&document, &projection, &boundaries);
    assert_combining_mark_selection_snaps(&document);

    Metric::new(
        "D8 CJK emoji combining tab geometry",
        "round_trip_display_columns",
        started,
        text.len() as u64,
        9,
        boundaries.len() as u64,
    )
}

/// Checks each grapheme boundary by mapping byte -> display column -> byte offset.
fn assert_grapheme_boundary_round_trips(
    document: &EditorDocument,
    projection: &VisualProjection,
    boundaries: &[(u64, u64)],
) {
    for &(byte, expected_col) in boundaries {
        assert_eq!(
            display_column_at_byte(document, 0, byte),
            Some(expected_col)
        );
        assert_eq!(
            byte_at_display_column(document, 0, expected_col),
            Some(ByteOffset(byte))
        );
        assert_eq!(
            projection.row_for_document_column(document, 0, byte, false),
            Some((0, expected_col))
        );
        assert_eq!(
            projection.wrap_hit_test(document, 0, 0, expected_col, 25),
            Some(ByteOffset(byte))
        );
    }
}

/// Preserves distinct backward (caret) and forward (selection-head) cluster snapping.
fn assert_combining_mark_selection_snaps(document: &EditorDocument) {
    assert_eq!(
        snap_grapheme_boundary(document, ByteOffset(5), false),
        Some(ByteOffset(4))
    );
    assert_eq!(
        snap_grapheme_boundary(document, ByteOffset(5), true),
        Some(ByteOffset(7))
    );
}
