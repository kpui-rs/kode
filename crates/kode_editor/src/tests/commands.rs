// @author kongweiguang

//! Acceptance regressions for line-ending preservation in editing commands.

use crate::{
    IndentUnit, duplicate_lines, indent_lines, line_start_offset, move_lines_down, move_lines_up,
    outdent_lines,
};

/// Moving lines preserves exact CRLF separators and the original line count.
#[test]
fn move_lines_preserves_crlf_and_line_count() {
    let down = move_lines_down("a\r\nb", 0, 0).unwrap();
    assert_eq!(down.text, "b\r\na");
    assert_eq!(down.text.lines().count(), 2);
    assert_eq!(down.cursor_line, 1);
    assert_eq!(down.cursor_byte, line_start_offset(&down.text, 1));

    let up = move_lines_up("a\r\nb\r\nc", 1, 1).unwrap();
    assert_eq!(up.text, "b\r\na\r\nc");
    assert_eq!(up.text.lines().count(), 3);
    let trailing = move_lines_down("a\r\n", 0, 0).unwrap();
    assert_eq!(trailing.text, "\r\na");
    let range = move_lines_down("a\r\nb\r\nc\r\nd", 1, 2).unwrap();
    assert_eq!(range.text, "a\r\nd\r\nb\r\nc");
}

/// Duplication and indentation retain CRLF instead of attaching CR to content.
#[test]
fn duplicate_indent_and_outdent_preserve_crlf() {
    let duplicated = duplicate_lines("a\r\nb", 0, 0).unwrap();
    assert_eq!(duplicated.text, "a\r\na\r\nb");
    let duplicated_last = duplicate_lines("a\r\nb", 1, 1).unwrap();
    assert_eq!(duplicated_last.text, "a\r\nb\r\nb");
    let trailing = duplicate_lines("a\r\n", 0, 0).unwrap();
    assert_eq!(trailing.text, "a\r\na\r\n");
    let range = duplicate_lines("a\r\nb\r\nc", 0, 1).unwrap();
    assert_eq!(range.text, "a\r\nb\r\na\r\nb\r\nc");

    let indented = indent_lines("a\r\nb", 0, 1, IndentUnit::Spaces(2)).unwrap();
    assert_eq!(indented.text, "  a\r\n  b");
    let outdented = outdent_lines(&indented.text, 0, 1, IndentUnit::Spaces(2)).unwrap();
    assert_eq!(outdented.text, "a\r\nb");
}

/// Reordering content does not rewrite unrelated mixed line-ending positions.
#[test]
fn move_lines_preserves_existing_mixed_ending_positions() {
    let result = move_lines_down("a\r\nb\nc", 0, 0).unwrap();
    assert_eq!(result.text, "b\r\na\nc");
}

/// Moving lines up and down at EOF without a trailing newline never fuses lines together.
#[test]
fn move_lines_eof_without_trailing_newline_and_multiline_crlf_roundtrip() {
    let up = move_lines_up("one\r\ntwo\r\nthree", 2, 2).unwrap();
    assert_eq!(up.text, "one\r\nthree\r\ntwo");
    assert_eq!(up.cursor_line, 1);

    let down = move_lines_down(&up.text, 1, 1).unwrap();
    assert_eq!(down.text, "one\r\ntwo\r\nthree");
    assert_eq!(down.cursor_line, 2);
    assert!(move_lines_down(&down.text, 2, 2).is_none());

    let block_up = move_lines_up("a\r\nb\r\nc", 1, 2).unwrap();
    assert_eq!(block_up.text, "b\r\nc\r\na");
    assert_eq!(block_up.cursor_line, 0);
    assert!(move_lines_up(&block_up.text, 0, 1).is_none());

    let block_down = move_lines_down(&block_up.text, 0, 1).unwrap();
    assert_eq!(block_down.text, "a\r\nb\r\nc");
    assert_eq!(block_down.cursor_line, 1);
    assert!(move_lines_down(&block_down.text, 1, 2).is_none());
}
