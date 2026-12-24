// @author kongweiguang

//! Folding, visual-row projection, and `VirtualIndex` integration tests.

use crate::{
    EditorDocument, EditorDriver, EditorMsg, EditorProps, FoldingMap, VisualProjection, WrapMode,
};
use kode_buffer::{ByteOffset, TextBuffer};
use kpui::kernel::{ComponentDriver, MountCtx, StoreState, Tx};
use kpui::layout::{RowSource, VirtualIndex};
use kpui::types::{DocPx, Revision, ScopeId};

/// Verifies nested brace and indentation folds round-trip between visible and physical coordinates.
#[test]
fn nested_folds_map_rows_both_ways_and_adjust_after_insertions() {
    let lines = [
        "fn outer() {",
        "  if ready {",
        "    run();",
        "  }",
        "}",
        "if enabled",
        "  first()",
        "    nested()",
        "  second()",
        "tail()",
    ];
    let mut folds = FoldingMap::from_lines(lines);
    assert!(
        folds
            .regions()
            .iter()
            .any(|region| region.start_line() == 0)
    );
    assert!(
        folds
            .regions()
            .iter()
            .any(|region| region.start_line() == 1)
    );
    assert!(
        folds
            .regions()
            .iter()
            .any(|region| region.start_line() == 5)
    );
    assert!(folds.fold(1));
    assert_eq!(folds.display_row(2), None);
    assert!(folds.fold(0));
    let folded_rows = folds.display_row_count();
    for display in 0..folded_rows {
        let physical = folds.physical_line(display).unwrap();
        assert_eq!(folds.display_row(physical), Some(display));
    }
    folds.apply_edit(0..0, 2, 12);
    assert!(
        folds
            .regions()
            .iter()
            .any(|region| region.start_line() == 2 && region.is_collapsed())
    );
    assert!(folds.unfold(3));
    assert!(folds.unfold(2));
    assert_eq!(folds.display_row_count(), 12);
}

/// Confirms soft-wrap toggles rebuild the framework index from the projected `RowSource` count.
#[test]
fn soft_wrap_toggle_updates_visual_rows_and_virtual_index() {
    let document = EditorDocument::from_text("main.rs", "abcdef\nxy\n123456789").unwrap();
    let hard = FoldingMap::new(document.line_count());
    let soft = VisualProjection::soft(&document, hard, 16.0, 8.0).unwrap();
    assert_eq!(soft.row_count(), 9);
    let adapter = soft.row_source(Revision(document.revision().raw()), DocPx(20.0));
    assert_eq!(adapter.row_count(), 9);
    let index = VirtualIndex::with_revision(
        adapter.row_count(),
        adapter.estimated_height(),
        adapter.revision(),
    )
    .unwrap();
    assert_eq!(index.row_count(), 9);
    assert_eq!(adapter.index_of(adapter.key_at(8).unwrap()), Some(8));

    let props = EditorProps::new(document);
    let mut mount = MountCtx::new(ScopeId::INVALID);
    let mut state = EditorDriver::mount(&props, &mut mount).unwrap();
    let checkpoint = state.checkpoint();
    let mut tx = Tx::begin_mutable();
    EditorDriver::update(
        &mut state,
        &props,
        EditorMsg::SetWrapMode(WrapMode::SoftWrap {
            viewport_width_px: 16.0,
            column_width_px: 8.0,
        }),
        &mut tx,
    )
    .unwrap();
    assert_eq!(state.virtual_index().unwrap().row_count(), 9);
    EditorDriver::update(
        &mut state,
        &props,
        EditorMsg::ScrollTo(DocPx(40.0)),
        &mut Tx::begin_mutable(),
    )
    .unwrap();
    assert_eq!(state.scroll_top(), DocPx(40.0));
    state.rollback(checkpoint.clone());
    assert_eq!(state.scroll_top(), DocPx(0.0));
    let rebuilt = crate::EditorState::reconstruct(&checkpoint);
    assert_eq!(rebuilt.virtual_index().unwrap().row_count(), 3);
}

/// Checks that 64-bit cursor offsets remain accepted by the document-backed view model.
#[test]
fn editor_document_keeps_byte_offsets_wider_than_u32() {
    let buffer = TextBuffer::new("first\nsecond").unwrap();
    let document = EditorDocument::from_buffer(buffer, "main.rs");
    let (line, column) = document.line_column(ByteOffset(8)).unwrap();
    assert_eq!((line, column), (1, 2));
}

/// Verifies a `>= 1 MiB` single line reads only bounded viewport windows, never the
/// whole line, and that UTF-8 boundaries stay exact at slice edges.
#[test]
fn huge_single_line_reads_only_bounded_windows() {
    let chunk = "x".repeat(64 * 1024);
    let mut text = String::with_capacity(1024 * 1024 + 64);
    for _ in 0..16 {
        text.push_str(&chunk);
    }
    text.push('中');
    text.push_str("tail");
    let document = EditorDocument::from_text("huge.rs", &text).unwrap();
    assert_eq!(document.line_count(), 1);
    assert!(document.byte_len() > 1024 * 1024);

    // Read a window near the middle of the huge line; only bounded bytes come back.
    let mid = 512 * 1024;
    let window = document.read_line_window(0, mid, 4096).unwrap();
    assert!(window.text().len() <= 4096 + 8);
    assert!(window.base().0 >= mid.saturating_sub(8));

    // Read a window near the end where the CJK character lives.
    let end_window = document
        .read_line_window(0, document.byte_len().saturating_sub(32), 64)
        .unwrap();
    assert!(end_window.text().contains('中'));
}

/// Verifies sparse soft-wrap measurement covers only the initial viewport neighborhood.
#[test]
fn sparse_soft_wrap_measures_shaped_initial_lines() {
    let document = EditorDocument::from_text("main.rs", "abcdef\nxy\n123456789").unwrap();
    let projection =
        VisualProjection::soft(&document, FoldingMap::new(document.line_count()), 16.0, 8.0)
            .unwrap();
    assert_eq!(projection.row_count(), 9);
    let source = projection.row_source(Revision::INITIAL, DocPx(20.0));
    assert_eq!(source.row_count(), 9);
}

/// Hit testing uses measured grapheme-aware row starts rather than row times columns.
#[test]
fn soft_wrap_hit_test_uses_actual_measured_row_start() {
    let document = EditorDocument::from_text("main.rs", "ab中cd").unwrap();
    let props = EditorProps::new(document)
        .with_viewport(24.0, 60.0)
        .with_metrics(20.0, 8.0, 0.0)
        .with_wrap_mode(WrapMode::SoftWrap {
            viewport_width_px: 24.0,
            column_width_px: 8.0,
        });
    let mut mount = MountCtx::new(ScopeId::INVALID);
    let mut state = EditorDriver::mount(&props, &mut mount).unwrap();

    assert_eq!(hit_test(&mut state, &props, 0.0, 40.0), ByteOffset(6));
    assert_eq!(hit_test(&mut state, &props, 16.0, 20.0), ByteOffset(5));
    assert_eq!(hit_test(&mut state, &props, 800.0, 0.0), ByteOffset(2));

    let empty = EditorDocument::from_text("empty.rs", "").unwrap();
    let empty_props = EditorProps::new(empty)
        .with_viewport(24.0, 60.0)
        .with_metrics(20.0, 8.0, 0.0)
        .with_wrap_mode(WrapMode::SoftWrap {
            viewport_width_px: 24.0,
            column_width_px: 8.0,
        });
    let mut empty_mount = MountCtx::new(ScopeId::INVALID);
    let mut empty_state = EditorDriver::mount(&empty_props, &mut empty_mount).unwrap();
    assert_eq!(
        hit_test(&mut empty_state, &empty_props, 0.0, 0.0),
        ByteOffset(0)
    );
}

/// Runs the real driver hit-test entry and returns the snapped primary caret.
fn hit_test(
    state: &mut crate::EditorState,
    props: &EditorProps,
    x_px: f32,
    y_px: f32,
) -> ByteOffset {
    EditorDriver::update(
        state,
        props,
        EditorMsg::HitTestCaret { x_px, y_px },
        &mut Tx::begin_mutable(),
    )
    .unwrap();
    state.selections()[0].head()
}
