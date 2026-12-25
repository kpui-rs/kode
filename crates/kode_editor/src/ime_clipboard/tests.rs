// @author kongweiguang

use super::{
    ClipboardEntry, ImeCompositionState, plan_copy_or_cut, plan_paste,
    resolve_relative_utf16_replace, utf8_byte_to_utf16_offset, utf16_to_utf8_byte_offset,
};

#[test]
fn utf16_round_trip_handles_cjk_and_surrogate_pair_emoji() {
    let sample = "a中😀b";
    let b_after_emoji = "a中😀".len();
    let u16_pos = utf8_byte_to_utf16_offset(sample, b_after_emoji);
    // ASCII (1) + CJK (1) + emoji surrogate pair (2) = 4 UTF-16 code units.
    assert_eq!(u16_pos, 4);
    assert_eq!(utf16_to_utf8_byte_offset(sample, u16_pos), b_after_emoji);
    // Relative replace of -2..0 replaces the 4-byte emoji cleanly.
    let repl = resolve_relative_utf16_replace(sample, b_after_emoji, -2..0, "OK");
    assert_eq!(&sample[repl.start_byte..repl.end_byte], "😀");
    assert_eq!(repl.text, "OK");
}

#[test]
fn ime_composition_isolates_preedit_until_commit_or_cancel() {
    let mut ime = ImeCompositionState::new();
    assert!(!ime.is_active());
    ime.update_preedit(5, "你好", 1..2);
    assert!(ime.is_active());
    assert_eq!(ime.anchor_byte(), 5);
    assert_eq!(ime.preedit_text(), "你好");
    assert_eq!(ime.cursor_utf16(), 1..2);

    let committed = ime.commit("你好世界");
    assert!(!ime.is_active());
    assert_eq!(committed, "你好世界");

    ime.update_preedit(9, "拼", 0..1);
    ime.cancel();
    assert!(!ime.is_active());
}

#[test]
fn smart_line_copy_and_paste_insert_before_current_line() {
    let doc = "alpha\nbeta\ngamma\n";
    let plan = plan_copy_or_cut(doc, std::slice::from_ref(&(8..8)), None);
    assert_eq!(plan.entries.len(), 1);
    assert!(plan.entries[0].is_entire_line);
    assert_eq!(plan.entries[0].text, "beta\n");
    assert_eq!(plan.cut_ranges, vec![6..11]);

    // Pasting full line onto empty caret inside "gamma" inserts at start of "gamma".
    let edits = plan_paste(doc, std::slice::from_ref(&(14..14)), &plan.entries);
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].start_byte, 11);
    assert_eq!(edits[0].end_byte, 11);
    assert_eq!(edits[0].text, "beta\n");
}

#[test]
fn multi_cursor_paste_distributes_matching_entries_and_sorts_descending() {
    let doc = "foo bar baz";
    let entries = vec![
        ClipboardEntry {
            text: "ONE".to_owned(),
            is_entire_line: false,
            first_line_indent: 0,
            file_path: None,
            line_range: None,
        },
        ClipboardEntry {
            text: "TWO".to_owned(),
            is_entire_line: false,
            first_line_indent: 0,
            file_path: None,
            line_range: None,
        },
    ];
    let edits = plan_paste(doc, &[0..3, 8..11], &entries);
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].start_byte, 8);
    assert_eq!(edits[0].text, "TWO");
    assert_eq!(edits[1].start_byte, 0);
    assert_eq!(edits[1].text, "ONE");
}
