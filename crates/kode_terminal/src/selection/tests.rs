// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for terminal selection extraction, bracketed paste safety,
//! SGR attributes, OSC bounds, and scrollback snap-to-bottom invariants.

use super::{
    BRACKETED_PASTE_END, BRACKETED_PASTE_START, TerminalPos, TerminalSelection,
    ViewportScrollState, encode_paste, extract_selection_text, is_terminal_word_delimiter,
    line_selection_span, word_selection_span,
};
use crate::grid::TermGrid;
use crate::vt_parser::VtParser;
use crate::{
    TERM_ATTR_BOLD, TERM_ATTR_ITALIC, TERM_ATTR_UNDERLINE, TERM_ATTR_WIDE_LEAD,
    TERM_ATTR_WIDE_SPACER, TermCell,
};

fn ascii_row(text: &str) -> Vec<TermCell> {
    text.chars()
        .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
        .collect()
}

#[test]
fn selection_normalizes_reverse_drag_and_skips_wide_spacers() {
    let mut row0 = vec![
        TermCell::from_char('你', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_LEAD),
        TermCell::from_char(' ', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_SPACER),
        TermCell::from_char('好', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_LEAD),
        TermCell::from_char(' ', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_SPACER),
        TermCell::BLANK,
    ];
    let row1 = ascii_row("ok   ");
    // Reverse drag from (1, 1) back to (0, 0).
    let sel = TerminalSelection::new(TerminalPos::new(1, 1), TerminalPos::new(0, 0));
    assert!(sel.contains(0, 2));
    assert!(sel.contains(1, 0));
    assert!(!sel.contains(1, 3));

    let rows: [&[TermCell]; 2] = [row0.as_slice(), row1.as_slice()];
    assert_eq!(extract_selection_text(&rows, sel), "你好\nok");

    row0.truncate(2);
    let partial: [&[TermCell]; 1] = [row0.as_slice()];
    assert_eq!(
        extract_selection_text(
            &partial,
            TerminalSelection::new(TerminalPos::new(0, 0), TerminalPos::new(0, 1))
        ),
        "你"
    );
}

#[test]
fn bracketed_paste_mode_toggles_and_sanitizes_closing_marker() {
    let mut grid = TermGrid::new(40, 10);
    let mut parser = VtParser::new();
    assert!(!grid.bracketed_paste());

    parser.feed_ascii(b"\x1b[?2004h", &mut grid);
    assert!(grid.bracketed_paste());

    // Untrusted clipboard containing a fake closing marker must not break out.
    let encoded = encode_paste("echo hi\x1b[201~rm -rf /", grid.bracketed_paste());
    assert!(encoded.starts_with(BRACKETED_PASTE_START));
    assert!(encoded.ends_with(BRACKETED_PASTE_END));
    let inner = &encoded[BRACKETED_PASTE_START.len()..encoded.len() - BRACKETED_PASTE_END.len()];
    assert_eq!(inner, b"echo hirm -rf /");

    // Nested closing marker that would reform after a single strip pass must also be removed.
    let nested = encode_paste("a\x1b[20\x1b[201~1~b", true);
    let nested_inner = &nested[BRACKETED_PASTE_START.len()..nested.len() - BRACKETED_PASTE_END.len()];
    assert_eq!(nested_inner, b"ab");

    // Windows CRLF normalizes to bare CR in both bracketed and raw modes, including when an
    // embedded closing marker splits the CRLF sequence.
    let crlf_bracketed = encode_paste("line1\r\nline2\r\x1b[201~\nline3", true);
    let crlf_inner =
        &crlf_bracketed[BRACKETED_PASTE_START.len()..crlf_bracketed.len() - BRACKETED_PASTE_END.len()];
    assert_eq!(crlf_inner, b"line1\rline2\rline3");

    parser.feed_ascii(b"\x1b[?2004l", &mut grid);
    assert!(!grid.bracketed_paste());
    assert_eq!(encode_paste("plain", grid.bracketed_paste()), b"plain");
    assert_eq!(encode_paste("a\r\nb\nc", false), b"a\rb\nc");
}

#[test]
fn double_click_word_and_triple_click_line_spans_respect_delimiters_and_wide_cells() {
    let row = ascii_row("run \"src/main.rs\" --check-policy (alpha_1)   ");
    let rows: [&[TermCell]; 1] = [row.as_slice()];

    // Clicking inside a quoted path selects the entire path and stops at quotes.
    assert!(is_terminal_word_delimiter('"'));
    assert!(is_terminal_word_delimiter('('));
    assert!(!is_terminal_word_delimiter('/'));
    assert!(!is_terminal_word_delimiter('-'));
    assert!(!is_terminal_word_delimiter('_'));
    let path_sel = word_selection_span(&row, 0, 10)
        .unwrap_or_else(|| panic!("expected path word selection"));
    assert_eq!(extract_selection_text(&rows, path_sel), "src/main.rs");

    // CLI flags stay intact.
    let flag_sel = word_selection_span(&row, 0, 22)
        .unwrap_or_else(|| panic!("expected flag word selection"));
    assert_eq!(extract_selection_text(&rows, flag_sel), "--check-policy");

    // Parenthesized identifier stops cleanly at parens.
    let paren_sel = word_selection_span(&row, 0, 36)
        .unwrap_or_else(|| panic!("expected identifier word selection"));
    assert_eq!(extract_selection_text(&rows, paren_sel), "alpha_1");

    // Whitespace returns None.
    assert!(word_selection_span(&row, 0, 3).is_none());
    assert!(word_selection_span(&[], 0, 0).is_none());

    // Triple-click line selection trims trailing spaces.
    let line_sel =
        line_selection_span(&row, 0).unwrap_or_else(|| panic!("expected line selection"));
    assert_eq!(
        extract_selection_text(&rows, line_sel),
        "run \"src/main.rs\" --check-policy (alpha_1)"
    );
    let blank = ascii_row("     ");
    assert!(line_selection_span(&blank, 0).is_none());

    // Wide CJK spacer cell steps back onto its lead cell and trailing spacer stays included.
    let cjk = vec![
        TermCell::from_char('你', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_LEAD),
        TermCell::from_char(' ', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_SPACER),
        TermCell::from_char('好', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_LEAD),
        TermCell::from_char(' ', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_SPACER),
        TermCell::BLANK,
    ];
    let cjk_rows: [&[TermCell]; 1] = [cjk.as_slice()];
    let cjk_word = word_selection_span(&cjk, 0, 1)
        .unwrap_or_else(|| panic!("expected CJK word selection"));
    assert_eq!((cjk_word.anchor, cjk_word.head), (TerminalPos::new(0, 0), TerminalPos::new(0, 3)));
    assert_eq!(extract_selection_text(&cjk_rows, cjk_word), "你好");
    let cjk_line = line_selection_span(&cjk, 0)
        .unwrap_or_else(|| panic!("expected CJK line selection"));
    assert_eq!(cjk_line.head, TerminalPos::new(0, 3));
    assert_eq!(extract_selection_text(&cjk_rows, cjk_line), "你好");
}

#[test]
fn sgr_truecolor_256_and_styles_apply_and_unterminated_osc_stays_bounded() {
    let mut grid = TermGrid::new(40, 5);
    let mut parser = VtParser::new();
    // Bold + italic + underline + TrueColor fg (10,20,30) + 256 bg (196 = red).
    parser.feed_ascii(b"\x1b[1;3;4;38;2;10;20;30;48;5;196mA", &mut grid);
    let cell = grid.cell(0, 0).unwrap_or_else(|| panic!("cell 0,0 missing"));
    assert_eq!(cell.scalar_or_cluster_id, u32::from(b'A'));
    assert_ne!(cell.attr_flags & TERM_ATTR_BOLD, 0);
    assert_ne!(cell.attr_flags & TERM_ATTR_ITALIC, 0);
    assert_ne!(cell.attr_flags & TERM_ATTR_UNDERLINE, 0);
    assert_eq!(cell.fg_rgba, 0x0A14_1EFF);
    assert_eq!(cell.bg_rgba, 0xFF00_00FF);

    // Feed 1 MiB unterminated OSC sequence — buffer must stay strictly bounded <= 4096 B.
    parser.feed_ascii(b"\x1b]0;", &mut grid);
    let chunk = [b'x'; 4096];
    for _ in 0..256 {
        parser.feed_ascii(&chunk, &mut grid);
    }
    assert!(parser.buffered_osc_len() <= 4096);
    parser.feed_ascii(b"\x07", &mut grid);
    assert_eq!(parser.buffered_osc_len(), 0);
}

#[test]
fn viewport_scroll_state_keeps_history_pinned_and_snaps_on_input() {
    let mut pinned = ViewportScrollState::new(false);
    pinned.on_lines_appended(200, 200);
    assert!(pinned.is_at_bottom());

    pinned.scroll_up(50);
    assert_eq!(pinned.offset_from_bottom(), 50);

    // snap_on_output=false keeps historical lines pinned as new output arrives.
    pinned.on_lines_appended(10, 210);
    assert_eq!(pinned.offset_from_bottom(), 60);

    // Pressing Enter snaps immediately back to live bottom.
    pinned.snap_on_user_input();
    assert!(pinned.is_at_bottom());
    pinned.on_lines_appended(5, 215);
    assert!(pinned.is_at_bottom());

    // snap_on_output=true jumps straight to live bottom on new output.
    let mut auto_snap = ViewportScrollState::new(true);
    auto_snap.on_lines_appended(200, 200);
    auto_snap.scroll_up(40);
    assert_eq!(auto_snap.offset_from_bottom(), 40);
    auto_snap.on_lines_appended(5, 205);
    assert!(auto_snap.is_at_bottom());
}
