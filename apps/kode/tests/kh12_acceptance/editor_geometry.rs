// @author kongweiguang
#![deny(unsafe_code)]

//! Sparse 10-million-row and public editor grapheme round-trip checks.

use kode_buffer::{ByteOffset, CursorSelection};
use kode_editor::{
    EditorDocument, EditorDriver, EditorMsg, EditorProps, FoldingMap, VisualProjection, WrapMode,
};
use kpui::kernel::{ComponentDriver, MountCtx, Tx};
use kpui::types::ScopeId;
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

/// Checks CJK, a joined emoji, combining marks, and tab stops through the public driver paths.
fn d8_grapheme_geometry_round_trip() -> Metric {
    let started = Instant::now();
    let text = "a中e\u{301}👩\u{200d}💻\tZ";
    let document = must(
        EditorDocument::from_text("geometry.rs", text),
        "create geometry document",
    );
    let props = EditorProps::new(document)
        .with_viewport(200.0, 40.0)
        .with_metrics(20.0, 8.0, 0.0)
        .with_wrap_mode(WrapMode::SoftWrap {
            viewport_width_px: 200.0,
            column_width_px: 8.0,
        });
    let mut mount = MountCtx::new(ScopeId::INVALID);
    let mut state = must(
        EditorDriver::mount(&props, &mut mount),
        "mount geometry editor",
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

    assert_grapheme_boundary_round_trips(&mut state, &props, &boundaries);
    assert_combining_mark_selection_snaps(&mut state, &props);

    Metric::new(
        "D8 CJK emoji combining tab geometry",
        "round_trip_display_columns",
        started,
        text.len() as u64,
        9,
        boundaries.len() as u64,
    )
}

/// Checks each public caret boundary by setting it and hit-testing its rendered geometry.
fn assert_grapheme_boundary_round_trips(
    state: &mut <EditorDriver as ComponentDriver>::State,
    props: &EditorProps,
    boundaries: &[(u64, u64)],
) {
    for &(byte, display_column) in boundaries {
        must(
            EditorDriver::update(
                state,
                props,
                EditorMsg::SetCaret(ByteOffset(byte)),
                &mut Tx::begin_mutable(),
            ),
            "set grapheme-boundary caret",
        );
        let caret = state.completion_anchor_rect(props);
        assert_eq!(caret.origin.x.0, display_column as f32 * 8.0);
        assert_eq!(
            state.selections().last().map(|selection| selection.head()),
            Some(ByteOffset(byte))
        );
        must(
            EditorDriver::update(
                state,
                props,
                EditorMsg::HitTestCaret {
                    x_px: caret.origin.x.0,
                    y_px: 1.0,
                },
                &mut Tx::begin_mutable(),
            ),
            "hit-test grapheme-boundary caret",
        );
        assert_eq!(
            state.selections().last().map(|selection| selection.head()),
            Some(ByteOffset(byte))
        );
    }
}

/// Preserves the distinct caret and selection snapping rules for a combining mark.
fn assert_combining_mark_selection_snaps(
    state: &mut <EditorDriver as ComponentDriver>::State,
    props: &EditorProps,
) {
    must(
        EditorDriver::update(
            state,
            props,
            EditorMsg::SetCaret(ByteOffset(5)),
            &mut Tx::begin_mutable(),
        ),
        "snap combining-mark caret",
    );
    assert_eq!(
        state.selections().last().map(|selection| selection.head()),
        Some(ByteOffset(4))
    );
    must(
        EditorDriver::update(
            state,
            props,
            EditorMsg::SetSelections(vec![CursorSelection::new(ByteOffset(5), ByteOffset(5))]),
            &mut Tx::begin_mutable(),
        ),
        "snap combining-mark selection",
    );
    assert_eq!(state.selections()[0].anchor(), ByteOffset(4));
    assert_eq!(state.selections()[0].head(), ByteOffset(7));
}
