// @author kongweiguang

//! Large-document visual projection and `VirtualIndex` viewport performance checks.

use crate::{EditorDocument, FoldingMap, VisualProjection};
use kpui::layout::{RowSource, VirtualIndex};
use kpui::types::{DocPx, Revision};
use std::time::Instant;

/// Projects a two-hundred-thousand-line document and confirms bounded `RowSource` access.
#[test]
fn visual_projection_indexes_large_document_fast() {
    let line_count = 200_000_usize;
    let mut text = String::with_capacity(line_count * 16);
    for line in 0..line_count {
        if line > 0 {
            text.push('\n');
        }
        text.push_str("let value = 1;");
    }
    let document = EditorDocument::from_text("main.rs", &text).unwrap();
    let started = Instant::now();
    let projection = VisualProjection::hard(FoldingMap::new(document.line_count()));
    let source = projection.row_source_for_document(
        &document,
        Revision(document.revision().raw()),
        DocPx(20.0),
    );
    let index = VirtualIndex::with_revision(
        source.row_count(),
        source.estimated_height(),
        source.revision(),
    )
    .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(index.row_count(), line_count as u64);
    assert_eq!(
        projection
            .position(line_count as u64 - 1)
            .map(|p| p.physical_line),
        Some(line_count as u64 - 1)
    );
    let key = source.key_at(0).unwrap();
    assert_eq!(source.index_of(key), Some(0));
    if !cfg!(debug_assertions) {
        assert!(
            elapsed.as_millis() < 20,
            "large document projection took {elapsed:?}"
        );
    }
}
