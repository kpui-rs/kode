// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for `VtParser`, `OSC 133` shell integration, and `> 4 KiB` OSC truncation guard.

use super::{MAX_OSC_TITLE_CHARS, Osc133Event, VtParser, VtSink, printable_ascii_prefix};

#[derive(Default)]
struct MockSink {
    private_modes: Vec<(u16, bool)>,
    sgr: Vec<Vec<u16>>,
    erased_lines: Vec<u16>,
    cursors: Vec<(u16, u16)>,
    osc133: Vec<Osc133Event>,
    links: Vec<Option<String>>,
    titles: Vec<String>,
    printed: Vec<u8>,
}

impl VtSink for MockSink {
    fn print_ascii(&mut self, bytes: &[u8]) {
        self.printed.extend_from_slice(bytes);
    }
    fn print_char(&mut self, _: char) {}
    fn move_cursor(&mut self, _: i32, _: i32) {}
    fn set_cursor(&mut self, r: u16, c: u16) {
        self.cursors.push((r, c));
    }
    fn erase_display(&mut self, _: u16) {}
    fn erase_line(&mut self, m: u16) {
        self.erased_lines.push(m);
    }
    fn insert_lines(&mut self, _: u16) {}
    fn delete_lines(&mut self, _: u16) {}
    fn delete_chars(&mut self, _: u16) {}
    fn insert_chars(&mut self, _: u16) {}
    fn erase_chars(&mut self, _: u16) {}
    fn set_scroll_region(&mut self, _: u16, _: u16) {}
    fn scroll(&mut self, _: u16, _: bool) {}
    fn set_sgr(&mut self, p: &[u16]) {
        self.sgr.push(p.to_vec());
    }
    fn set_private_mode(&mut self, m: u16, e: bool) {
        self.private_modes.push((m, e));
    }
    fn set_title(&mut self, title: &str) {
        self.titles.push(title.to_owned());
    }
    fn set_hyperlink(&mut self, uri: Option<&str>) {
        self.links.push(uri.map(str::to_owned));
    }
    fn osc_133(&mut self, event: Osc133Event) {
        self.osc133.push(event);
    }
    fn reset(&mut self) {}
}

#[test]
fn csi_empty_after_private_mode_never_panics_and_dispatches_standard_csi() {
    let mut parser = VtParser::new();
    let mut sink = MockSink::default();
    parser.feed_ascii(b"\x1b[?25l\x1b[m\x1b[K\x1b[H\x1b[>4;2m", &mut sink);
    assert_eq!(sink.private_modes, vec![(25, false)]);
    assert_eq!(sink.sgr, vec![vec![0]]);
    assert_eq!(sink.erased_lines, vec![0]);
    assert_eq!(sink.cursors, vec![(1, 1)]);
}

#[test]
fn printable_prefix_matches_reference_for_all_bytes_and_offsets() {
    for position in 0..40 {
        for value in 0..=u8::MAX {
            let mut bytes = [b'A'; 40];
            bytes[position] = value;
            let expected = bytes
                .iter()
                .position(|&byte| !(0x20..=0x7e).contains(&byte))
                .unwrap_or(bytes.len());
            assert_eq!(printable_ascii_prefix(&bytes), expected);
        }
    }
}

#[test]
fn osc133_events_and_unterminated_4kib_guard() {
    let mut parser = VtParser::new();
    let mut sink = MockSink::default();
    parser.feed_ascii(
        b"\x1b]133;A\x07\x1b]133;B\x1b\\\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;D;42\x1b\\",
        &mut sink,
    );
    assert_eq!(
        sink.osc133,
        vec![
            Osc133Event::PromptStart,
            Osc133Event::CommandStart,
            Osc133Event::OutputStart,
            Osc133Event::CommandFinished { exit_code: Some(0) },
            Osc133Event::CommandFinished {
                exit_code: Some(42)
            },
        ]
    );

    // Unterminated OSC-8 payload exceeding 4 KiB must stay bounded and discard cleanly.
    let mut huge = Vec::with_capacity(8192 + 32);
    huge.extend_from_slice(b"\x1b]8;;https://example.com/");
    huge.extend(std::iter::repeat_n(b'a', 8192));
    parser.feed_ascii(&huge, &mut sink);
    assert!(parser.buffered_osc_len() <= 4096);
    assert!(sink.links.is_empty());

    // Closing the oversized OSC resets parser to Ground so subsequent text prints normally.
    parser.feed_ascii(b"\x07ok", &mut sink);
    assert!(sink.links.is_empty());
    assert_eq!(parser.buffered_osc_len(), 0);
    assert_eq!(sink.printed, b"ok");
}

#[test]
fn osc_titles_sanitize_control_chars_trim_and_clamp_length() {
    let mut parser = VtParser::new();
    let mut sink = MockSink::default();
    parser.feed_ascii(b"\x1b]0;  hi\r\n\t\x7f\xc2\x85kode  \x07", &mut sink);
    assert_eq!(sink.titles, vec!["hikode"]);

    let long = "T".repeat(MAX_OSC_TITLE_CHARS + 50);
    let seq = format!("\x1b]2;{long}\x1b\\");
    parser.feed_ascii(seq.as_bytes(), &mut sink);
    assert_eq!(
        sink.titles.last().map(String::as_str),
        Some("T".repeat(MAX_OSC_TITLE_CHARS).as_str())
    );

    // Direct TermGrid::set_title enforces identical sanitization and clamping.
    let mut grid = crate::grid::TermGrid::new(20, 4);
    let dirty_long = format!(" \x08{}\x7f ", "X".repeat(MAX_OSC_TITLE_CHARS + 20));
    grid.set_title(&dirty_long);
    assert_eq!(grid.title().chars().count(), MAX_OSC_TITLE_CHARS);
    assert!(grid.title().chars().all(|ch| ch == 'X'));
}
