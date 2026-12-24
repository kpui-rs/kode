// @author kongweiguang

//! Regression tests for sparse soft-wrap checkpoints and exact caret mapping.

use super::super::geometry::LineGeometry;
use super::VisualProjection;
use crate::{EditorDocument, FoldingMap};

/// Resolves segments beyond the retained break cap from the last exact checkpoint.
#[test]
fn two_mib_ascii_wrap_resolves_segment_beyond_retained_break_cap() {
    let text = "x".repeat(2 * 1024 * 1024);
    let document = EditorDocument::from_text("huge.rs", &text).unwrap();
    let projection = VisualProjection::soft(
        &document,
        FoldingMap::new(document.line_count()),
        80.0 * 8.0,
        8.0,
    )
    .unwrap();

    assert_eq!(
        projection.wrap_start_byte(&document, 0, 16_385, 80),
        Some(1_310_800)
    );
    let first_row = projection.first_row_for_line(0).unwrap();
    let (row, column) = projection
        .row_for_document_column(&document, 0, 1_310_800, false)
        .unwrap();
    assert_eq!(row, first_row + 16_385);
    assert_eq!(column, 0);
    assert_eq!(
        projection.wrap_start_byte(&document, 0, 16_386, 80),
        Some(1_310_880)
    );
    assert_eq!(
        projection.wrap_start_byte(&document, 0, 26_214, 80),
        Some(2_097_120)
    );
    let (last_row, last_column) = projection
        .row_for_document_column(&document, 0, text.len() as u64, false)
        .unwrap();
    assert_eq!(last_row, first_row + 26_214);
    assert_eq!(last_column, 32);
}

/// Bounded measurement matches a full-line shaped reference across the 64 KiB seam.
#[test]
fn bounded_wrap_measurement_matches_full_line_reference_at_grapheme_seam() {
    let mut text = "x".repeat(65_532);
    text.push_str("👩\u{200d}💻");
    text.push_str("ab中cd");
    let document = EditorDocument::from_text("emoji.rs", &text).unwrap();
    let projection = VisualProjection::soft(
        &document,
        FoldingMap::new(document.line_count()),
        80.0 * 8.0,
        8.0,
    )
    .unwrap();
    let geometry = LineGeometry::new(&text, 0);
    let (breaks, _) = geometry.wrap_breaks_after(80, 0);

    assert_eq!(projection.row_count(), breaks.len() as u64 + 1);
    for (index, expected) in breaks.into_iter().enumerate() {
        assert_eq!(
            projection.wrap_start_byte(&document, 0, index as u64 + 1, 80),
            Some(expected as u64)
        );
    }
}
