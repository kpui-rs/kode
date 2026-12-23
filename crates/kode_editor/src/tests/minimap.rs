// @author kongweiguang

//! Minimap sampling and pointer mapping acceptance tests for large documents.

use crate::{DEFAULT_MINIMAP_BLOCK_LIMIT, MiniColor, MinimapSnapshot};

/// Keeps a two-hundred-thousand-line overview bounded by its sample limit.
#[test]
fn minimap_sampling_is_bounded_for_two_hundred_thousand_lines() {
    let mut samples = 0_usize;
    let snapshot = MinimapSnapshot::build(200_000, DEFAULT_MINIMAP_BLOCK_LIMIT, |line| {
        samples += 1;
        if line % 2 == 0 {
            (MiniColor::Code, 180)
        } else {
            (MiniColor::Comment, 90)
        }
    });
    assert_eq!(snapshot.line_count(), 200_000);
    assert_eq!(snapshot.blocks().len(), DEFAULT_MINIMAP_BLOCK_LIMIT);
    assert_eq!(samples, DEFAULT_MINIMAP_BLOCK_LIMIT);
    assert_eq!(
        snapshot.blocks().first().map(|block| block.first_line()),
        Some(0)
    );
    assert_eq!(
        snapshot.blocks().last().map(|block| block.end_line()),
        Some(200_000)
    );
}

/// Maps drag positions to exact source rows and clamps overscroll to the document ends.
#[test]
fn minimap_drag_maps_to_scroll_row_without_narrowing() {
    let snapshot = MinimapSnapshot::build(200_000, 32, |_| (MiniColor::Plain, 0));
    assert_eq!(snapshot.pointer_to_line(0.0, 1000.0), Some(0));
    assert_eq!(snapshot.pointer_to_line(500.0, 1000.0), Some(100_000));
    assert_eq!(snapshot.pointer_to_line(1000.0, 1000.0), Some(199_999));
    assert_eq!(snapshot.pointer_to_line(-10.0, 1000.0), Some(0));
    assert_eq!(
        snapshot.line_to_scroll_offset(199_999, 20.0, 900.0),
        Some(3_999_530.0)
    );
    assert_eq!(snapshot.pointer_to_line(1.0, 0.0), None);
}
