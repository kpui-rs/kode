// @author kongweiguang
#![deny(unsafe_code)]

//! DD-03 tests covering multicursor `edit_each`, `CursorMemory`, smart auto-pairs,
//! CJK-kinsoku word wrap with bidirectional mapping, and cached `FoldingMap` sticky queries.

use kode_buffer::{LineEnding, TextBuffer, UndoTree};

use crate::editing_helpers::{
    AutoPairDecision, before_gap, inside_empty_pair, newline_between_brackets, plan_pair_insert,
    should_auto_close,
};
use crate::multicursor::{
    CURSOR_MEMORY_LIMIT, CursorMemory, MultiCursorCommand, MultiCursorEditOptions, SelectionSet,
};
use crate::view::word_wrap::{
    WrappedEdge, compute_word_wrap_breaks, doc_byte_to_visual, move_visual_vertical, no_line_end,
    no_line_start, visual_to_doc_byte, wrapped_home_end,
};
use crate::{EditorDocument, FoldingMap, Language, VisualProjection};

#[test]
fn ten_cursor_edit_each_replaces_backspaces_enters_tabs_pastes_and_undoes_atomically() {
    let source = (0..10)
        .map(|i| format!("item_{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut buffer = TextBuffer::new(&source).unwrap();
    let mut undo = UndoTree::new();

    // Build 10 selections covering "item_0" .. "item_9".
    let ranges: Vec<(usize, usize)> = (0..10)
        .map(|i| {
            let start = buffer.line_to_offset(i).unwrap().0 as usize;
            (start, start + 6)
        })
        .collect();
    let mut set = SelectionSet::from_ranges(ranges, 0);
    let opts = MultiCursorEditOptions::default()
        .with_language(Some(Language::Rust))
        .with_line_ending(LineEnding::CrLf);

    // Replace-selection insert across all 10 cursors, reverted with ONE UndoTree undo.
    let inserted = set.edit_each(&source, &MultiCursorCommand::InsertText("val".to_owned()), &opts);
    assert_eq!(inserted.text.matches("val").count(), 10);
    assert!(!inserted.text.contains("item_"));
    let tx = inserted.to_buffer_transaction(buffer.revision());
    undo.commit_atomic_non_coalescing(&mut buffer, tx).unwrap();
    assert_eq!(buffer.read_text().unwrap(), inserted.text);
    assert!(undo.undo(&mut buffer).unwrap());
    assert_eq!(buffer.read_text().unwrap(), source);

    // Per-line multi-cursor paste distributes one line to each cursor.
    let mut paste_set = SelectionSet::from_ranges(
        (0..3)
            .map(|i| {
                let s = buffer.line_to_offset(i).unwrap().0 as usize;
                (s, s + 6)
            })
            .collect(),
        0,
    );
    let pasted = paste_set.edit_each(
        &source,
        &MultiCursorCommand::Paste("alpha\nbeta\ngamma\n".to_owned()),
        &opts,
    );
    assert!(pasted.text.starts_with("alpha\nbeta\ngamma\n"));

    // Enter between {|} splits into 3 lines using the target CRLF line ending.
    let brace = "fn main() {}";
    let mut brace_set = SelectionSet::single(11);
    let split = brace_set.edit_each(brace, &MultiCursorCommand::Enter, &opts);
    assert_eq!(split.text, "fn main() {\r\n    \r\n}");
    assert_eq!(brace_set.primary().head, "fn main() {\r\n    ".len());

    // Backspace inside empty pair deletes both delimiters.
    let parens = "()";
    let mut bs_set = SelectionSet::single(1);
    let deleted = bs_set.edit_each(parens, &MultiCursorCommand::Backspace, &opts);
    assert_eq!(deleted.text, "");

    // Forward Delete removes next char at every cursor.
    let lines = "ab\ncd";
    let mut del_set = SelectionSet::from_ranges(vec![(0, 0), (3, 3)], 0);
    let fwd = del_set.edit_each(lines, &MultiCursorCommand::DeleteForward, &opts);
    assert_eq!(fwd.text, "b\nd");

    // Tab indent and Shift+Tab outdent on multi-line selection.
    let block = "line1\nline2\nline3";
    let mut tab_set = SelectionSet::from_ranges(vec![(0, block.len())], 0);
    let indented = tab_set.edit_each(block, &MultiCursorCommand::IndentTab, &opts);
    assert_eq!(indented.text, "    line1\n    line2\n    line3");
    let outdented = tab_set.edit_each(&indented.text, &MultiCursorCommand::OutdentTab, &opts);
    assert_eq!(outdented.text, block);

    // Line comment toggling merges overlapping selections on the same line group.
    let mut cmt_set = SelectionSet::from_ranges(vec![(0, 0), (2, 2), (6, 6)], 0);
    let commented = cmt_set.edit_each(block, &MultiCursorCommand::ToggleLineComment, &opts);
    assert_eq!(commented.text, "// line1\n// line2\nline3");
    let uncommented = cmt_set.edit_each(&commented.text, &MultiCursorCommand::ToggleLineComment, &opts);
    assert_eq!(uncommented.text, block);
}

#[test]
fn multicursor_indent_outdent_and_comment_preserve_carets_and_noop_cursors() {
    let opts = MultiCursorEditOptions::default()
        .with_line_ending(LineEnding::Lf)
        .with_tab_width(4)
        .with_language(Some(Language::Rust));

    // Shift+Tab on a collapsed caret dedents without selecting the whole line.
    let indented_line = "    let x = 1;";
    let mut caret_set = SelectionSet::single(8);
    let dedented = caret_set.edit_each(indented_line, &MultiCursorCommand::OutdentTab, &opts);
    assert_eq!(dedented.text, "let x = 1;");
    assert_eq!(caret_set.primary().anchor, 4);
    assert_eq!(caret_set.primary().head, 4);

    // Selection ending at col 0 excludes the trailing line for Tab and Shift+Tab.
    let trailing = "alpha\nbeta\ngamma";
    let mut col0_set = SelectionSet::from_ranges(vec![(0, 11)], 0);
    let ind_col0 = col0_set.edit_each(trailing, &MultiCursorCommand::IndentTab, &opts);
    assert_eq!(ind_col0.text, "    alpha\n    beta\ngamma");
    assert_eq!(col0_set.primary().ordered(), (0, 19));
    let ded_col0 = col0_set.edit_each(&ind_col0.text, &MultiCursorCommand::OutdentTab, &opts);
    assert_eq!(ded_col0.text, trailing);
    assert_eq!(col0_set.primary().ordered(), (0, 11));

    // No-op cursor on an unindented/blank line is preserved alongside active cursors.
    let mixed_indent = "unindented\n    indented";
    let mut mixed_set = SelectionSet::from_ranges(vec![(2, 2), (15, 15)], 0);
    let out_mixed = mixed_set.edit_each(mixed_indent, &MultiCursorCommand::OutdentTab, &opts);
    assert_eq!(out_mixed.text, "unindented\nindented");
    assert_eq!(mixed_set.len(), 2);
    assert_eq!(mixed_set.selections()[0].head, 2);
    assert_eq!(mixed_set.selections()[1].head, 11);

    // Explicit delimiters (e.g. Haskell `-- `) work with blank-line cursor preservation.
    let hs = "\nfoo = 1\nbar = 2";
    let mut hs_set = SelectionSet::from_ranges(vec![(0, 0), (1, 1), (9, 9)], 0);
    let hs_cmd = MultiCursorCommand::ToggleLineCommentWith {
        prefix: "-- ",
        suffix: "",
    };
    let hs_cmt = hs_set.edit_each(hs, &hs_cmd, &opts);
    assert_eq!(hs_cmt.text, "\n-- foo = 1\n-- bar = 2");
    assert_eq!(hs_set.len(), 3);
    let hs_uncmt = hs_set.edit_each(&hs_cmt.text, &hs_cmd, &opts);
    assert_eq!(hs_uncmt.text, hs);
    assert_eq!(hs_set.len(), 3);
}

#[test]
fn multicursor_whole_word_vertical_line_ends_toggle_and_50_step_cursor_memory() {
    let text = "foo foobar foo;\nshort\nfoo end";
    // Caret inside first "foo": Ctrl+D selects whole word and skips "foobar".
    let mut set = SelectionSet::single(1);
    assert_eq!(set.add_next_occurrence(text, true), Some((0, 3)));
    assert_eq!(set.add_next_occurrence(text, true), Some((11, 14)));
    assert_eq!(set.add_next_occurrence(text, true), Some((22, 25)));
    assert_eq!(set.add_next_occurrence(text, true), None);
    assert_eq!(set.len(), 3);

    // Alt+Click inside a non-empty selection removes it when len > 1.
    assert!(set.toggle_cursor(12));
    assert_eq!(set.len(), 2);

    // Vertical cursors preserve goal column across the shorter middle line.
    let vtext = "0123456789\nab\n0123456789";
    let mut vset = SelectionSet::single(8);
    assert!(vset.add_cursor_vertically(vtext, true, 4));
    assert!(vset.add_cursor_vertically(vtext, true, 4));
    let heads: Vec<usize> = vset.selections().iter().map(|c| c.head).collect();
    assert_eq!(heads, vec![8, 13, 22]);

    // add_cursors_to_line_ends places carets on every covered line end (excluding col-0 tail).
    let mut end_set = SelectionSet::from_ranges(vec![(0, 14)], 0);
    assert_eq!(end_set.add_cursors_to_line_ends(vtext), 2);
    assert_eq!(end_set.selections()[0].head, 10);
    assert_eq!(end_set.selections()[1].head, 13);

    // CursorMemory keeps at most 50 entries and skips stale revisions.
    let mut mem = CursorMemory::new();
    for i in 0..70 {
        mem.record(SelectionSet::single(i).snapshot(), 1);
    }
    assert_eq!(mem.undo_len(), CURSOR_MEMORY_LIMIT);
    let current = SelectionSet::single(99).snapshot();
    let undone = mem.undo(current.clone(), 1).expect("undo at matching rev");
    assert_eq!(undone.selections[0].head, 69);
    let redone = mem.redo(undone, 1).expect("redo at matching rev");
    assert_eq!(redone.selections[0].head, 99);
    assert!(mem.undo(current, 2).is_none(), "stale revision must be skipped");
}

#[test]
fn smart_auto_pairs_matrix_covers_backtick_rust_lifetime_apostrophe_quotes_and_wrap() {
    assert!(before_gap(None));
    assert!(before_gap(Some(' ')));
    assert!(before_gap(Some(')')));
    assert!(!before_gap(Some('a')));

    // Rust exempts single quote so lifetimes like `'a` do not auto-close.
    assert!(!should_auto_close(Some(Language::Rust), '\'', None, None));
    assert!(should_auto_close(Some(Language::Python), '\'', None, None));
    assert!(should_auto_close(Some(Language::Rust), '`', None, None));
    assert!(should_auto_close(Some(Language::Rust), '"', None, None));

    // Apostrophe, escaped quote, and repeated triple quotes do not auto-close.
    assert!(!should_auto_close(Some(Language::Python), '\'', Some('n'), None));
    assert!(!should_auto_close(Some(Language::Rust), '"', Some('\\'), None));
    assert!(!should_auto_close(Some(Language::Python), '\'', Some('\\'), None));
    assert!(!should_auto_close(Some(Language::Python), '"', Some('"'), None));
    assert!(!should_auto_close(Some(Language::Markdown), '`', Some('`'), None));

    // Overtyping closing delimiters skips over them instead of doubling.
    for close in [')', ']', '}', '"', '`'] {
        assert_eq!(
            plan_pair_insert(Some(Language::Rust), close, false, None, Some(close)),
            AutoPairDecision::SkipClosing
        );
    }
    assert_eq!(
        plan_pair_insert(Some(Language::Python), '\'', false, None, Some('\'')),
        AutoPairDecision::SkipClosing
    );

    // Rust lifetime context `&'static` never auto-closes `'`.
    assert_eq!(
        plan_pair_insert(Some(Language::Rust), '\'', false, Some('&'), None),
        AutoPairDecision::InsertLiteral
    );
    assert_eq!(
        plan_pair_insert(Some(Language::Rust), '\'', false, Some('&'), Some(' ')),
        AutoPairDecision::InsertLiteral
    );

    // Empty-pair double-delete checks.
    assert!(inside_empty_pair(Some(Language::Rust), "()", 1));
    assert!(inside_empty_pair(Some(Language::Rust), "[]", 1));
    assert!(inside_empty_pair(Some(Language::Rust), "{}", 1));
    assert!(inside_empty_pair(Some(Language::Rust), "\"\"", 1));
    assert!(inside_empty_pair(Some(Language::Python), "''", 1));
    assert!(inside_empty_pair(Some(Language::Markdown), "``", 1));
    assert!(!inside_empty_pair(Some(Language::Rust), "''", 1));
    assert!(!inside_empty_pair(Some(Language::Python), "\"a\"\"b\"", 3));
    assert!(!inside_empty_pair(Some(Language::Rust), "\\\"\"", 2));

    // Selection wrapping chains `(` then `"`.
    assert_eq!(
        plan_pair_insert(Some(Language::Rust), '(', true, None, Some('x')),
        AutoPairDecision::InsertPair {
            open: '(',
            close: ')'
        }
    );
    let mut sel = SelectionSet::from_ranges(vec![(0, 4)], 0);
    let opts = MultiCursorEditOptions::default().with_language(Some(Language::Rust));
    let step1 = sel.edit_each("word", &MultiCursorCommand::InsertText("(".to_owned()), &opts);
    assert_eq!(step1.text, "(word)");
    let step2 = sel.edit_each(
        &step1.text,
        &MultiCursorCommand::InsertText("\"".to_owned()),
        &opts,
    );
    assert_eq!(step2.text, "(\"word\")");

    // Enter between {|} yields 3 lines using configured EOL.
    let (inserted, caret_rel) =
        newline_between_brackets("    {", "}", 4, false, LineEnding::CrLf).expect("split pair");
    assert_eq!(inserted, "\r\n        \r\n    ");
    assert_eq!(caret_rel, "\r\n        ".len());
}

#[test]
fn word_wrap_cjk_kinsoku_indent_cap_bidirectional_mapping_and_visual_motion() {
    // Continuation indent capped at width / 2: 12 leading spaces with width 16 -> 0 indent.
    let deep = "            alpha beta gamma delta";
    let deep_breaks = compute_word_wrap_breaks(deep, 16, 4);
    assert_eq!(deep_breaks.continuation_indent_cells, 0);

    // 4 leading spaces with width 20 -> 4 continuation indent cells (<= 10).
    let normal = "    alpha beta gamma delta epsilon";
    let normal_breaks = compute_word_wrap_breaks(normal, 20, 4);
    assert_eq!(normal_breaks.continuation_indent_cells, 4);
    assert!(normal_breaks.rows() >= 2);

    // CJK kinsoku: closing punctuation must not start a wrapped row, opening must not end one.
    let cjk = "你好世界，欢迎使用编辑器（测试）";
    assert!(no_line_start('，'));
    assert!(no_line_end('（'));
    let cjk_breaks = compute_word_wrap_breaks(cjk, 10, 4);
    assert!(cjk_breaks.rows() >= 2);
    for &start in &cjk_breaks.seg_starts {
        let first = cjk[start..].chars().next().expect("seg start char");
        assert!(!no_line_start(first), "kinsoku violated at seg start: {first}");
        let prev = cjk[..start].chars().next_back().expect("seg end char");
        assert!(!no_line_end(prev), "kinsoku violated at seg end: {prev}");
    }

    // Bidirectional (seg_idx, seg_rel_byte) <-> doc_byte round-trip for seg_idx > 0.
    for (byte, _) in cjk.char_indices() {
        let (seg, seg_rel) = doc_byte_to_visual(cjk, &cjk_breaks, byte);
        assert_eq!(visual_to_doc_byte(cjk, &cjk_breaks, seg, seg_rel), byte);
    }

    // VisualProjection::word integration round-trips above segment 0.
    let doc = EditorDocument::from_text("wrap.md", cjk).unwrap();
    let proj = VisualProjection::word(&doc, FoldingMap::new(1), 10.0 * 8.0, 8.0, 4).unwrap();
    assert!(proj.row_count() >= 2);
    let deep_byte = cjk.len() as u64 - 3;
    let (seg, rel) = proj.doc_byte_to_visual(&doc, 0, deep_byte).unwrap();
    assert!(seg >= 1);
    assert_eq!(proj.visual_to_doc_byte(&doc, 0, seg, rel), Some(deep_byte));

    // Visual vertical move crosses wrapped segments and preserves goal column.
    let sample = "alpha beta gamma delta epsilon";
    let breaks = compute_word_wrap_breaks(sample, 12, 4);
    assert!(breaks.rows() >= 3);
    let (down1, goal) = move_visual_vertical(sample, 3, 1, None, 12, 4);
    assert!(breaks.seg_of_byte(down1) == 1);
    let (down2, _) = move_visual_vertical(sample, down1, 1, Some(goal), 12, 4);
    assert!(breaks.seg_of_byte(down2) == 2);
    let (up1, _) = move_visual_vertical(sample, down2, -1, Some(goal), 12, 4);
    assert_eq!(up1, down1);

    // wrapped_home_end stays within the active visual segment.
    let seg1_range = breaks.range_of_seg(1, sample.len());
    let mid_seg1 = seg1_range.start + 1;
    assert_eq!(
        wrapped_home_end(sample, &breaks, mid_seg1, WrappedEdge::SmartHome),
        seg1_range.start
    );
    assert_eq!(
        wrapped_home_end(sample, &breaks, mid_seg1, WrappedEdge::End),
        seg1_range.end
    );
}

#[test]
fn folding_map_caches_sticky_index_and_binary_searches_visible_range() {
    let source = concat!(
        "fn outer() {\n",     // 0
        "    if a {\n",       // 1
        "        let x = 1;\n", // 2
        "        let y = 2;\n", // 3
        "    }\n",            // 4
        "    let z = 3;\n",   // 5
        "}\n",                // 6
        "fn tail() {}\n",     // 7
    );
    let mut map = FoldingMap::from_source_with_language(source, Some(Language::Rust));
    let rev0 = map.revision();

    // Repeated calls return the exact same cached StickyScopeIndex allocation.
    let ptr1 = map.sticky_index() as *const _;
    let ptr2 = map.sticky_index() as *const _;
    assert_eq!(ptr1, ptr2);
    assert_eq!(map.sticky_scopes_at(3).len(), 2);

    // Folding invalidates cache, increments revision, and updates visible-range queries.
    assert!(map.fold(1));
    assert!(map.revision() > rev0);
    assert!(map.is_line_hidden(2));
    assert!(map.is_line_hidden(3));
    assert!(!map.is_line_hidden(1));
    assert_eq!(map.visible_physical_lines(0..6), vec![0, 1, 4, 5, 6, 7]);
    assert_eq!(map.visible_runs_in_display_range(0..6), vec![0..2, 4..8]);
    assert_eq!(map.regions_in_line_range(1..5).len(), 1);
}
