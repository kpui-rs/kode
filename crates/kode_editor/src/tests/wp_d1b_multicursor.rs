// @author kongweiguang
#![deny(unsafe_code)]

//! Wave D / WP-D1b regression tests: multi-cursor, soft-wrap `VisualLayoutMap`, gutter, IME, edit ops.

use crate::commands::{duplicate_lines, move_lines_up};
use crate::editing_ops::{
    SortLinesOptions, delete_lines, extend_semantic_selection, join_lines, sort_lines,
    trim_trailing_whitespace, wrap_or_close_pair,
};
use crate::layout_map::{
    DEFAULT_BOTTOM_OVERSCROLL_FRACTION, GUTTER_BLAME_WIDTH_PX, GUTTER_DIAG_DOT_PX,
    GUTTER_FOLD_CHEVRON_PX, GUTTER_GIT_BAR_VISUAL_PX, GutterColumns, GutterLayoutConfig,
    VisualLayoutMap, VisualLayoutParams, bottom_overscroll_lines, compute_max_scroll_top,
};
use crate::multicursor::{MAX_MULTI_CURSORS, SelectionSet};
use kode_buffer::{ByteOffset, Edit, EditTransaction, TextBuffer};

#[test]
fn ten_cursor_atomic_insert_delete_newline_and_single_undo() {
    let source = (0..10)
        .map(|i| format!("line{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut buffer = TextBuffer::new(&source).unwrap();
    let mut set = SelectionSet::from_ranges(
        (0..10)
            .map(|i| {
                let start = buffer.line_to_offset(i).unwrap().0 as usize;
                (start, start)
            })
            .collect(),
        0,
    );
    assert_eq!(set.len(), 10);

    let inserted = set.apply_insert(&source, "foo");
    assert_eq!(inserted.text.matches("fooline").count(), 10);
    let edits = inserted
        .edits
        .iter()
        .map(|e| {
            Edit::new(
                ByteOffset(e.start as u64),
                ByteOffset(e.end as u64),
                &e.replacement,
            )
        })
        .collect();
    let tx = EditTransaction::new(buffer.revision(), edits, None, None);
    let mut undo = kode_buffer::UndoTree::new();
    undo.apply(&mut buffer, tx).unwrap();
    assert_eq!(buffer.read_text().unwrap(), inserted.text);

    // Single undo rolls back all 10 cursor insertions atomically.
    assert!(undo.undo(&mut buffer).unwrap());
    assert_eq!(buffer.read_text().unwrap(), source);

    // Adjacent cross-newline backward delete merges cleanly without panicking.
    let deleted = set.apply_delete_backward(&inserted.text);
    assert_eq!(deleted.text.matches("foline").count(), 10);
    let with_nl = set.apply_insert(&deleted.text, "\n");
    assert_eq!(with_nl.text.matches('\n').count(), 19);
}

#[test]
fn multicursor_alt_j_select_all_cap_box_select_and_cursor_undo() {
    let text = "let a = foo + foo;\nlet b = foo;\nshort\nlet c = foo;";
    let first = text.find("foo").unwrap();
    let mut set = SelectionSet::from_ranges(vec![(first, first + 3)], 0);
    assert!(set.append_next_occurrence(text).is_some());
    assert_eq!(set.len(), 2);
    assert!(set.remove_last());
    assert_eq!(set.len(), 1);
    assert!(set.undo_cursor());
    assert_eq!(set.len(), 2);
    assert!(set.redo_cursor());
    assert_eq!(set.len(), 1);

    let (count, truncated) = set.select_all_occurrences(text);
    assert_eq!(count, 4);
    assert!(!truncated);
    assert!(set.collapse_to_primary());
    assert_eq!(set.len(), 1);

    // Cap enforcement at MAX_MULTI_CURSORS.
    let huge = "a ".repeat(MAX_MULTI_CURSORS + 50);
    let mut huge_set = SelectionSet::from_ranges(vec![(0, 1)], 0);
    let (capped, was_truncated) = huge_set.select_all_occurrences(&huge);
    assert_eq!(capped, MAX_MULTI_CURSORS);
    assert!(was_truncated);

    // Alt+Click toggle keeps at least 1 cursor.
    let mut toggle = SelectionSet::single(5);
    assert!(!toggle.toggle_cursor_at(5));
    assert!(toggle.toggle_cursor_at(10));
    assert_eq!(toggle.len(), 2);
    assert!(toggle.toggle_cursor_at(10));
    assert_eq!(toggle.len(), 1);

    // Split selection into line cursors & column box select.
    let mut lines = SelectionSet::from_ranges(vec![(0, text.len())], 0);
    assert_eq!(lines.split_into_line_cursors(text), 4);
    let mut box_sel = SelectionSet::single(0);
    assert_eq!(box_sel.column_box_select(text, 0, 2, 2, 8), 3);
}

#[test]
fn soft_wrap_visual_layout_map_hit_test_round_trips_within_one_glyph() {
    let long = "0123456789abcdef".repeat(5); // 80 chars -> 4 segments at 20 cols
    let char_adv = 8.0_f32;
    let gutter_w = 50.0_f32;
    let line_h = 25.0_f32;
    // usable_w = 218 - (50 + 8) = 160 -> 20 cols/segment
    let map = VisualLayoutMap::build(
        VisualLayoutParams {
            doc_rev: 1,
            layout_prefs_rev: 1,
            viewport_width_px: 218.0,
            gutter_width_px: gutter_w,
            line_height_px: line_h,
            char_advance_px: char_adv,
            word_wrap: true,
        },
        [(0_u64, long.as_str())],
    );
    assert_eq!(map.visual_rows.len(), 4);

    // Sample every 4px across all 4 wrapped segments.
    for seg in 0..4 {
        let y = seg as f32 * line_h + 10.0;
        let mut x = gutter_w + 8.0;
        while x <= 218.0 {
            let hit = map
                .hit_test(x, y, 0.0, |_| Some(long.as_str()))
                .expect("hit inside wrapped segment");
            assert_eq!(hit.logical_line, 0);
            assert_eq!(hit.wrap_seg_idx, seg as u16);
            let rect = map
                .caret_rect_in_segment(0, hit.wrap_seg_idx, hit.byte_offset, 0.0, &long)
                .expect("caret rect exists");
            assert!(
                (rect.origin.x.0 - x).abs() <= char_adv + 0.01,
                "seg {seg} x={x} mapped to caret x={}",
                rect.origin.x.0
            );
            x += 4.0;
        }
    }

    // Boundary offset 20 resolves to start of segment 1 (not end of segment 0).
    let boundary = map.caret_rect(0, 20, 0.0, &long).expect("boundary rect");
    assert!((boundary.origin.y.0 - line_h).abs() < 0.01);
    assert!((boundary.origin.x.0 - (gutter_w + 8.0)).abs() < 0.01);

    // Clicking past right edge snaps to THAT segment's end, not line start.
    let seg2_end = map
        .hit_test(500.0, 2.0 * line_h + 5.0, 0.0, |_| Some(long.as_str()))
        .expect("right-edge hit");
    assert_eq!(seg2_end.wrap_seg_idx, 2);
    assert_eq!(seg2_end.byte_offset, map.visual_rows[2].byte_end);
}

#[test]
fn dynamic_gutter_order_and_40_percent_bottom_overscroll() {
    let base = GutterColumns::compute(GutterLayoutConfig::default(), 99, 8.0);
    assert_eq!(base.blame_w, 0.0);
    assert_eq!(base.fold_w, GUTTER_FOLD_CHEVRON_PX);
    assert_eq!(base.diag_w, GUTTER_DIAG_DOT_PX);
    assert_eq!(base.git_bar_w, GUTTER_GIT_BAR_VISUAL_PX);
    assert!(base.blame_x <= base.fold_x);
    assert!(base.fold_x < base.diag_x);
    assert!(base.diag_x < base.line_num_x);
    assert!(base.line_num_x < base.git_bar_x);

    let with_blame = GutterColumns::compute(
        GutterLayoutConfig {
            show_blame: true,
            ..GutterLayoutConfig::default()
        },
        100_000,
        8.0,
    );
    assert_eq!(with_blame.blame_w, GUTTER_BLAME_WIDTH_PX);
    assert!(with_blame.total_width_px > base.total_width_px + GUTTER_BLAME_WIDTH_PX);

    let max_scroll = compute_max_scroll_top(100, 25.0, 500.0, DEFAULT_BOTTOM_OVERSCROLL_FRACTION);
    assert!((max_scroll - 2200.0).abs() < 0.01);
    assert_eq!(bottom_overscroll_lines(20), 8);
}

#[test]
fn idea_editing_ops_join_delete_sort_trim_semantic_select_and_wrap() {
    assert_eq!(
        join_lines("fn a() {\n    body\n}", 0, 1),
        "fn a() { body\n}"
    );
    assert_eq!(delete_lines("a\nb\nc", 1, 1), "a\nc");
    assert_eq!(
        sort_lines(
            "10\n2\n1",
            0,
            2,
            SortLinesOptions {
                numeric: true,
                ..SortLinesOptions::default()
            }
        ),
        "1\n2\n10"
    );
    assert_eq!(trim_trailing_whitespace("a  \t\r\nb \n"), "a\r\nb\n");
    assert_eq!(
        wrap_or_close_pair("val", '('),
        Some(("(val)".to_owned(), 4))
    );
    let expr = "call(alpha_beta)";
    let (ws, we) = extend_semantic_selection(expr, 7, 7);
    assert_eq!(&expr[ws..we], "alpha_beta");
    let (ps, pe) = extend_semantic_selection(expr, ws, we);
    assert_eq!(&expr[ps..pe], "(alpha_beta)");
    let moved = move_lines_up("a\nb\nc", 1, 1).unwrap();
    assert_eq!(moved.text, "b\na\nc");
    let dup = duplicate_lines("a\nb", 0, 0).unwrap();
    assert_eq!(dup.text, "a\na\nb");
}

#[test]
fn duplicate_command_handles_inline_selections_and_merged_line_blocks() {
    use crate::multicursor::{MultiCursorCommand, MultiCursorEditOptions, SelectionSet};
    let opts = MultiCursorEditOptions::default();

    // Two inline partial selections on one line duplicate right after themselves.
    let mut inline = SelectionSet::from_ranges(vec![(0, 3), (6, 9)], 0);
    let out = inline.edit_each("foo + foo\n", &MultiCursorCommand::Duplicate, &opts);
    assert_eq!(out.text, "foofoo + foofoo\n");
    assert_eq!(inline.len(), 2);
    assert_eq!((inline.selections()[0].start(), inline.selections()[0].end()), (3, 6));
    assert_eq!((inline.selections()[1].start(), inline.selections()[1].end()), (12, 15));

    // Two collapsed carets on the same line merge so the line duplicates exactly once.
    let mut same_line = SelectionSet::from_ranges(vec![(1, 1), (4, 4)], 1);
    let out_same = same_line.edit_each("alpha\nbeta\n", &MultiCursorCommand::Duplicate, &opts);
    assert_eq!(out_same.text, "alpha\nalpha\nbeta\n");
    assert_eq!(same_line.len(), 1);
    assert_eq!(same_line.primary().head, 10);

    // Two collapsed carets on separate lines duplicate both lines and keep both carets.
    let mut two_lines = SelectionSet::from_ranges(vec![(2, 2), (8, 8)], 0);
    let out_two = two_lines.edit_each("alpha\nbeta\n", &MultiCursorCommand::Duplicate, &opts);
    assert_eq!(out_two.text, "alpha\nalpha\nbeta\nbeta\n");
    assert_eq!(two_lines.len(), 2);
    assert_eq!(two_lines.selections()[0].head, 8);
    assert_eq!(two_lines.selections()[1].head, 19);
}

#[test]
fn join_lines_handles_whitespace_blank_lines_crlf_and_eof_newline() {
    assert_eq!(join_lines("alpha  \n   beta\ngamma", 0, 0), "alpha beta\ngamma");
    assert_eq!(join_lines("a\n   \nb\n   c\nd", 0, 3), "a b c\nd");
    assert_eq!(join_lines("a  \r\n   b\r\nc\r\n", 0, 0), "a b\r\nc\r\n");
    assert_eq!(join_lines("a\r\nb\r\n", 0, 1), "a b\r\n");
    // Final content line with trailing EOF newline must not consume the trailing newline.
    assert_eq!(join_lines("a\nb\n", 1, 1), "a\nb\n");
    assert_eq!(join_lines("single", 0, 0), "single");
}

#[test]
fn toggle_case_selection_handles_unicode_word_under_caret_and_cycles() {
    use crate::editing_ops::toggle_case_selection;

    let (t1, r1) = toggle_case_selection("let café = 1;", 6, 6);
    assert_eq!(t1, "let CAFÉ = 1;");
    assert_eq!(&t1[r1.0..r1.1], "CAFÉ");
    let (t2, r2) = toggle_case_selection(&t1, r1.0, r1.1);
    assert_eq!(t2, "let café = 1;");
    assert_eq!(&t2[r2.0..r2.1], "café");

    // Caret immediately after a word toggles that word; mixed case goes UPPER first.
    let (m1, mr1) = toggle_case_selection("Hello world", 5, 5);
    assert_eq!(m1, "HELLO world");
    assert_eq!(mr1, (0, 5));
    let (m2, mr2) = toggle_case_selection(&m1, mr1.0, mr1.1);
    assert_eq!(m2, "hello world");
    assert_eq!(mr2, (0, 5));

    // Expanding Unicode case mapping preserves the grown selection range for round-trip toggle.
    let (sz1, sr1) = toggle_case_selection("ß", 0, 1);
    assert_eq!(sz1, "SS");
    assert_eq!(sr1, (0, 2));
    let (sz2, sr2) = toggle_case_selection(&sz1, sr1.0, sr1.1);
    assert_eq!(sz2, "ss");
    assert_eq!(sr2, (0, 2));

    // Whitespace / uncased runs are clean no-ops.
    assert_eq!(toggle_case_selection("   ", 1, 1), ("   ".to_owned(), (1, 1)));
    assert_eq!(toggle_case_selection("1234", 0, 4), ("1234".to_owned(), (0, 4)));
}

#[test]
fn sort_lines_preserves_lf_crlf_trailing_newline_and_stability() {
    let asc = SortLinesOptions::default();
    let desc = SortLinesOptions {
        descending: true,
        ..SortLinesOptions::default()
    };
    assert_eq!(sort_lines("c\na\nb\n", 0, usize::MAX, asc), "a\nb\nc\n");
    assert_eq!(sort_lines("c\na\nb\n", 0, usize::MAX, desc), "c\nb\na\n");
    assert_eq!(sort_lines("c\r\na\r\nb\r\n", 0, usize::MAX, asc), "a\r\nb\r\nc\r\n");
    assert_eq!(sort_lines("c\r\na\r\nb", 0, usize::MAX, asc), "a\r\nb\r\nc");
    assert_eq!(sort_lines("z\nfoo\nbar\na\n", 1, 2, asc), "z\nbar\nfoo\na\n");

    let ci = SortLinesOptions {
        case_insensitive: true,
        ..SortLinesOptions::default()
    };
    assert_eq!(
        sort_lines("B\na\nb\nA\n", 0, usize::MAX, ci),
        "a\nA\nB\nb\n"
    );
}

#[test]
fn delete_line_multicursor_handles_non_adjacent_adjacent_crlf_and_eof() {
    use crate::multicursor::{MultiCursorCommand, MultiCursorEditOptions, SelectionSet};
    let opts = MultiCursorEditOptions::default();

    // Non-adjacent lines keep distinct carets cleanly shifted.
    let mut non_adj = SelectionSet::from_ranges(vec![(1, 1), (9, 9)], 0);
    let out = non_adj.edit_each("aaa\nbbb\nccc\nddd\n", &MultiCursorCommand::DeleteLine, &opts);
    assert_eq!(out.text, "bbb\nddd\n");
    assert_eq!(non_adj.len(), 2);
    assert_eq!(non_adj.selections()[0].head, 0);
    assert_eq!(non_adj.selections()[1].head, 4);

    // Adjacent lines including final line without trailing newline coalesce cleanly.
    let mut adj = SelectionSet::from_ranges(vec![(4, 4), (8, 8)], 0);
    let out_adj = adj.edit_each("aaa\nbbb\nccc", &MultiCursorCommand::DeleteLine, &opts);
    assert_eq!(out_adj.text, "aaa");
    assert_eq!(adj.len(), 1);
    assert_eq!(adj.primary().head, 3);

    // Two carets on the same line delete it only once.
    let mut same = SelectionSet::from_ranges(vec![(0, 0), (2, 2)], 1);
    let out_same = same.edit_each("one\r\ntwo\r\nthree\r\n", &MultiCursorCommand::DeleteLine, &opts);
    assert_eq!(out_same.text, "two\r\nthree\r\n");
    assert_eq!(same.len(), 1);
    assert_eq!(same.primary().head, 0);

    // Multi-byte UTF-8 and last line without trailing newline delete cleanly.
    let src = "α\nβ\nγ";
    let gamma_pos = src.find('γ').unwrap();
    let mut utf8 = SelectionSet::from_ranges(vec![(0, 0), (gamma_pos, gamma_pos)], 0);
    let out_utf8 = utf8.edit_each(src, &MultiCursorCommand::DeleteLine, &opts);
    assert_eq!(out_utf8.text, "β");
}
