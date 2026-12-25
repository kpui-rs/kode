// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for `RowX` pixel hit-testing, `disjoint + pending` gestures,
//! sticky vertical goal navigation, multi-cursor edits, and context-menu anchoring.

use super::*;

#[test]
fn row_x_maps_cjk_wide_cells_tabs_and_half_cell_affinity() {
    let metrics = RowMetrics {
        cell_width_px: 10.0,
        line_height_px: 20.0,
        tab_width: 4,
        wrap_columns: None,
    };
    let line = "a\t中b";
    let layout = RowXLayout::build(line, metrics);
    // 'a' at [0, 10px), '\t' expands col 1 -> 4 at [10, 40px), wide CJK at [40, 60px), 'b' at [60, 70px).
    assert_eq!(layout.byte_at_x(0, 0.0), 0);
    assert_eq!(layout.byte_at_x(0, 4.0), 0);
    assert_eq!(layout.byte_at_x(0, 6.0), 1);
    assert_eq!(layout.byte_at_x(0, 20.0), 1); // left half of tab
    assert_eq!(layout.byte_at_x(0, 35.0), 2); // right half of tab
    assert_eq!(layout.byte_at_x(0, 45.0), 2); // left half of wide CJK char
    assert_eq!(layout.byte_at_x(0, 55.0), 5); // right half of wide CJK char (3 UTF-8 bytes)
    assert_eq!(layout.byte_at_x(0, 68.0), 6); // past 'b'
    assert_eq!(layout.byte_at_x(0, 500.0), 6);

    assert_eq!(layout.position_at_byte(2), (0, 40.0));
    assert_eq!(layout.position_at_byte(5), (0, 60.0));
}

#[test]
fn row_x_soft_wraps_wide_cjk_without_splitting_clusters() {
    let metrics = RowMetrics {
        cell_width_px: 10.0,
        line_height_px: 20.0,
        tab_width: 4,
        wrap_columns: Some(5),
    };
    let line = "ab中cd";
    let layout = RowXLayout::build(line, metrics);
    // Row 0: "ab" + wide CJK + "c" (cols 0,1,2..4,4..5 -> 5 cols). Row 1: "d" (col 0..1).
    assert_eq!(layout.wrap_row_count(), 2);
    assert_eq!(layout.position_at_byte(5), (0, 40.0));
    assert_eq!(layout.position_at_byte(6), (0, 50.0));
    assert_eq!(layout.byte_at_x(1, 4.0), 6);
    assert_eq!(layout.byte_at_x(1, 8.0), 7);

    // Wide CJK cluster must wrap intact to row 1 when only 1 cell remains on row 0.
    let tight = RowMetrics {
        wrap_columns: Some(3),
        ..metrics
    };
    let tight_layout = RowXLayout::build("ab中", tight);
    assert_eq!(tight_layout.wrap_row_count(), 2);
    assert_eq!(tight_layout.clusters()[2].wrap_row, 1);
    assert_eq!(tight_layout.clusters()[2].byte_start, 2);
    assert_eq!(tight_layout.clusters()[2].byte_end, 5);
}

#[test]
fn double_click_word_and_triple_click_line_drag_select_cleanly() {
    let text = "fn hello_world() {}\nlet 中文词 = 1;\n";
    let mut session = EditorPointerSession::new(0);

    // Double click inside "hello_world" then drag across punctuation run "()"
    session.pointer_down(text, 5, 2, PointerGestureModifiers::default());
    session.pointer_move(text, 14);
    assert!(session.pointer_up(text));
    assert_eq!(session.disjoint().primary().ordered(), (3, 16));

    // Double click inside the 3-character CJK word run
    session.pointer_down(text, 27, 2, PointerGestureModifiers::default());
    assert!(session.pointer_up(text));
    let (s, e) = session.disjoint().primary().ordered();
    assert_eq!(&text[s..e], "中文词");

    // Triple click selects entire second line including trailing '\n'
    session.pointer_down(text, 24, 3, PointerGestureModifiers::default());
    assert!(session.pointer_up(text));
    let (ls, le) = session.disjoint().primary().ordered();
    assert_eq!(&text[ls..le], "let 中文词 = 1;\n");
}

#[test]
fn pending_drag_cancels_cleanly_and_alt_click_toggles_multicursor() {
    let text = "alpha beta gamma";
    let mut session = EditorPointerSession::new(2);

    // Start drag, preview differs from disjoint, then cancel -> disjoint stays untouched.
    session.pointer_down(text, 0, 1, PointerGestureModifiers::default());
    assert!(session.pointer_move(text, 10));
    assert_eq!(session.render_selections(text)[0].ordered(), (0, 10));
    assert_eq!(session.disjoint().primary().ordered(), (2, 2));
    assert!(session.cancel_pending());
    assert_eq!(session.pending(), None);
    assert_eq!(session.disjoint().primary().ordered(), (2, 2));

    // Alt+Click adds second cursor and edits both atomically.
    session.pointer_down(
        text,
        6,
        1,
        PointerGestureModifiers {
            shift: false,
            alt: true,
        },
    );
    assert_eq!(session.disjoint().len(), 2);
    let mut set = session.disjoint().clone();
    let outcome = set.apply_insert(text, "X");
    assert_eq!(outcome.text, "alXpha Xbeta gamma");
    session.set_disjoint(set);

    // Alt+Click on existing caret removes it back down to 1 cursor.
    let caret_pos = session.disjoint().selections()[0].head;
    session.pointer_down(
        &outcome.text,
        caret_pos,
        1,
        PointerGestureModifiers {
            shift: false,
            alt: true,
        },
    );
    assert_eq!(session.disjoint().len(), 1);
}

#[test]
fn shift_vertical_preserves_sticky_goal_column_across_blank_line() {
    let text = "abcdef\n\nabcdef";
    let metrics = RowMetrics {
        cell_width_px: 10.0,
        line_height_px: 20.0,
        tab_width: 4,
        wrap_columns: None,
    };
    let mut session = EditorPointerSession::new(5);
    session.move_vertical_with_goal(text, metrics, VerticalStep::Down, SelectionMode::Extend);
    assert_eq!(session.disjoint().primary().anchor, 5);
    assert_eq!(session.disjoint().primary().head, 7); // blank line clamped
    assert_eq!(session.disjoint().primary().preferred_x_px, Some(50.0));

    session.move_vertical_with_goal(text, metrics, VerticalStep::Down, SelectionMode::Extend);
    assert_eq!(session.disjoint().primary().anchor, 5);
    assert_eq!(session.disjoint().primary().head, 13); // restored to col 5 on line 3
}

#[test]
fn context_menu_anchor_culls_editor_pinned_menu_off_viewport() {
    let mut session = EditorPointerSession::new(0);
    let screen = ContextMenuAnchor::PinnedToScreen {
        x_px: 120.0,
        y_px: 240.0,
    };
    assert!(screen.is_visible_in_viewport(50, 80));

    let editor = ContextMenuAnchor::PinnedToEditor {
        line: 10,
        byte_col: 4,
        offset_x_px: 2.0,
        offset_y_px: 18.0,
    };
    session.open_context_menu(editor);
    assert!(editor.is_visible_in_viewport(5, 25));
    assert!(!editor.is_visible_in_viewport(11, 40));
    assert!(session.close_context_menu());
    assert_eq!(session.context_menu(), None);
}
