// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for active/inactive indent guide projection.

#[test]
fn active_indent_guides_span_blank_lines_and_highlight_cursor_scope() {
    let lines = [
        "fn demo() {",
        "    if true {",
        "        work();",
        "",
        "        more();",
        "    }",
        "}",
    ];
    let guides = super::compute_indent_guides(&lines, 4, 4);
    assert_eq!(guides[0].len(), 0);
    assert_eq!(guides[2].len(), 2);
    assert!(!guides[2][0].active);
    assert!(guides[2][1].active);
    // Interior blank line preserves both enclosing guides.
    assert_eq!(guides[3].len(), 2);
    assert!(guides[3][1].active);
}
