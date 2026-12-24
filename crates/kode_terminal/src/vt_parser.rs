// @author kongweiguang

//! Worker-owned VT100/xterm parser with bounded CSI and OSC storage.

const CSI_CAPACITY: usize = 128;
const OSC_CAPACITY: usize = 4096;
const TITLE_CAPACITY: usize = 256;

/// Operations understood by the terminal grid and by standalone parser tests.
pub trait VtSink {
    /// Writes a contiguous printable ASCII run.
    fn print_ascii(&mut self, bytes: &[u8]);
    /// Writes one non-ASCII scalar or replacement character.
    fn print_char(&mut self, value: char);
    /// Moves the cursor relative to its current position.
    fn move_cursor(&mut self, row_delta: i32, col_delta: i32);
    /// Places the cursor using one-based terminal coordinates.
    fn set_cursor(&mut self, row: u16, col: u16);
    /// Erases the requested display region.
    fn erase_display(&mut self, mode: u16);
    /// Erases the requested cursor line region.
    fn erase_line(&mut self, mode: u16);
    /// Inserts blank lines at the current cursor row.
    fn insert_lines(&mut self, count: u16);
    /// Deletes lines beginning at the current cursor row.
    fn delete_lines(&mut self, count: u16);
    /// Deletes cells beginning at the current cursor column.
    fn delete_chars(&mut self, count: u16);
    /// Inserts blank cells beginning at the current cursor column.
    fn insert_chars(&mut self, count: u16);
    /// Fills cells beginning at the cursor with the current erase style.
    fn erase_chars(&mut self, count: u16);
    /// Sets the inclusive one-based vertical scrolling region.
    fn set_scroll_region(&mut self, top: u16, bottom: u16);
    /// Scrolls the active region upward or downward.
    fn scroll(&mut self, count: u16, down: bool);
    /// Applies SGR parameters in their original order.
    fn set_sgr(&mut self, params: &[u16]);
    /// Enables or disables a DEC private mode.
    fn set_private_mode(&mut self, mode: u16, enabled: bool);
    /// Sets the bounded terminal window title.
    fn set_title(&mut self, title: &str);
    /// Sets the OSC-8 link used by subsequently written cells.
    fn set_hyperlink(&mut self, uri: Option<&str>);
    /// Resets terminal screen and parser-visible grid state.
    fn reset(&mut self);
    /// Reports a bell without changing grid contents.
    fn bell(&mut self) {}
    /// Moves to the first column of the current row.
    fn carriage_return(&mut self) {
        self.set_cursor(0, 1);
    }
    /// Advances one row and scrolls when needed.
    fn line_feed(&mut self) {
        self.move_cursor(1, 0);
    }
    /// Moves the cursor back one column.
    fn backspace(&mut self) {
        self.move_cursor(0, -1);
    }
    /// Moves the cursor to the next tab stop.
    fn horizontal_tab(&mut self) {
        self.move_cursor(0, 8);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParseState {
    Ground,
    Escape,
    Csi,
    Osc,
    OscEscape,
}

/// Incremental ANSI parser whose escape payload buffers have fixed upper bounds.
#[derive(Clone, Debug)]
pub struct VtParser {
    state: ParseState,
    csi: [u8; CSI_CAPACITY],
    csi_len: usize,
    osc: Vec<u8>,
    osc_discard: bool,
}

impl Default for VtParser {
    fn default() -> Self {
        Self::new()
    }
}

impl VtParser {
    /// Creates a parser with reusable escape buffers.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: ParseState::Ground,
            csi: [0; CSI_CAPACITY],
            csi_len: 0,
            osc: Vec::with_capacity(OSC_CAPACITY),
            osc_discard: false,
        }
    }

    /// Parses a contiguous ASCII span without routing printable bytes through UTF-8 decoding.
    #[inline]
    pub fn feed_ascii<S: VtSink>(&mut self, mut bytes: &[u8], sink: &mut S) {
        while !bytes.is_empty() {
            if self.state == ParseState::Ground {
                let run = printable_ascii_prefix(bytes);
                if run > 0 {
                    sink.print_ascii(&bytes[..run]);
                    bytes = &bytes[run..];
                    continue;
                }
            }
            let byte = bytes[0];
            bytes = &bytes[1..];
            self.feed_byte(byte, sink);
        }
    }

    /// Feeds a Unicode scalar from the streaming UTF-8 decoder.
    #[inline]
    pub fn feed_char<S: VtSink>(&mut self, value: char, sink: &mut S) {
        if value.is_ascii() {
            let mut byte = [0; 1];
            self.feed_ascii(value.encode_utf8(&mut byte).as_bytes(), sink);
        } else if self.state == ParseState::Ground {
            sink.print_char(value);
        } else {
            let mut bytes = [0; 4];
            let encoded = value.encode_utf8(&mut bytes).as_bytes();
            for byte in encoded {
                self.feed_byte(*byte, sink);
            }
        }
    }

    /// Returns the number of bytes retained in the bounded OSC buffer.
    #[must_use]
    pub fn buffered_osc_len(&self) -> usize {
        self.osc.len()
    }

    fn feed_byte<S: VtSink>(&mut self, byte: u8, sink: &mut S) {
        match self.state {
            ParseState::Ground => self.ground(byte, sink),
            ParseState::Escape => self.escape(byte, sink),
            ParseState::Csi => self.csi_byte(byte, sink),
            ParseState::Osc => self.osc_byte(byte, sink),
            ParseState::OscEscape => {
                if byte == b'\\' || byte == 0x07 {
                    self.finish_osc(sink);
                } else {
                    self.append_osc(0x1b);
                    if byte == 0x1b {
                        self.state = ParseState::OscEscape;
                    } else {
                        self.append_osc(byte);
                        self.state = ParseState::Osc;
                    }
                }
            }
        }
    }

    fn ground<S: VtSink>(&mut self, byte: u8, sink: &mut S) {
        match byte {
            0x1b => self.state = ParseState::Escape,
            b'\r' => sink.carriage_return(),
            b'\n' => sink.line_feed(),
            b'\t' => sink.horizontal_tab(),
            0x08 => sink.backspace(),
            0x07 => sink.bell(),
            0x00..=0x1f | 0x7f => {}
            0x20..=0x7e => sink.print_ascii(&[byte]),
            0x80..=0xff => {}
        }
    }

    fn escape<S: VtSink>(&mut self, byte: u8, sink: &mut S) {
        self.state = ParseState::Ground;
        match byte {
            b'[' => {
                self.csi_len = 0;
                self.state = ParseState::Csi;
            }
            b']' => {
                self.osc.clear();
                self.osc_discard = false;
                self.state = ParseState::Osc;
            }
            b'c' => sink.reset(),
            b'7' | b'8' | b'(' | b')' | b'=' | b'>' => {}
            0x1b => self.state = ParseState::Escape,
            _ => {}
        }
    }

    fn csi_byte<S: VtSink>(&mut self, byte: u8, sink: &mut S) {
        if byte == 0x1b {
            self.csi_len = 0;
            self.state = ParseState::Escape;
            return;
        }
        if (0x40..=0x7e).contains(&byte) {
            self.apply_csi(byte, sink);
            self.csi_len = 0;
            self.state = ParseState::Ground;
        } else if self.csi_len < self.csi.len() {
            self.csi[self.csi_len] = byte;
            self.csi_len += 1;
        } else {
            self.csi_len = 0;
            self.state = ParseState::Ground;
        }
    }

    fn apply_csi<S: VtSink>(&self, final_byte: u8, sink: &mut S) {
        let csi_bytes = &self.csi[..self.csi_len];
        if matches!(csi_bytes.first(), Some(b'>' | b'<' | b'=' | b'!')) {
            return;
        }
        let (private, param_bytes) = match csi_bytes.strip_prefix(b"?") {
            Some(rest) => (true, rest),
            None => (false, csi_bytes),
        };
        let (params, count) = parse_params(param_bytes);
        let first = parameter(&params, count, 0, 1);
        let second = parameter(&params, count, 1, 1);
        if private {
            if matches!(final_byte, b'h' | b'l') {
                let enabled = final_byte == b'h';
                for mode in params[..count].iter().copied() {
                    sink.set_private_mode(mode, enabled);
                }
            }
            return;
        }
        match final_byte {
            b'A' => sink.move_cursor(-i32::from(first), 0),
            b'B' => sink.move_cursor(i32::from(first), 0),
            b'C' => sink.move_cursor(0, i32::from(first)),
            b'D' => sink.move_cursor(0, -i32::from(first)),
            b'E' => sink.move_cursor(i32::from(first), 0),
            b'F' => sink.move_cursor(-i32::from(first), 0),
            b'G' => sink.set_cursor(0, first),
            b'd' => sink.set_cursor(first, 0),
            b'H' | b'f' => sink.set_cursor(first, second),
            b'J' => sink.erase_display(parameter(&params, count, 0, 0)),
            b'K' => sink.erase_line(parameter(&params, count, 0, 0)),
            b'L' => sink.insert_lines(first),
            b'M' => sink.delete_lines(first),
            b'P' => sink.delete_chars(first),
            b'@' => sink.insert_chars(first),
            b'X' => sink.erase_chars(first),
            b'r' => sink.set_scroll_region(first, parameter(&params, count, 1, u16::MAX)),
            b'S' => sink.scroll(first, false),
            b'T' => sink.scroll(first, true),
            b'm' => sink.set_sgr(&params[..count]),
            _ => {}
        }
    }

    fn osc_byte<S: VtSink>(&mut self, byte: u8, sink: &mut S) {
        match byte {
            0x07 => self.finish_osc(sink),
            0x1b => self.state = ParseState::OscEscape,
            _ => self.append_osc(byte),
        }
    }

    fn append_osc(&mut self, byte: u8) {
        if self.osc.len() < OSC_CAPACITY {
            self.osc.push(byte);
        } else {
            self.osc_discard = true;
        }
    }

    fn finish_osc<S: VtSink>(&mut self, sink: &mut S) {
        if !self.osc_discard {
            self.apply_osc(sink);
        }
        self.osc.clear();
        self.osc_discard = false;
        self.state = ParseState::Ground;
    }

    fn apply_osc<S: VtSink>(&self, sink: &mut S) {
        let Ok(text) = core::str::from_utf8(&self.osc) else {
            return;
        };
        if let Some((command, payload)) = text.split_once(';') {
            match command {
                "0" | "2" => {
                    let title: String = payload
                        .chars()
                        .filter(|value| !value.is_control())
                        .take(TITLE_CAPACITY)
                        .collect();
                    sink.set_title(&title);
                }
                "8" => {
                    let Some((_, uri)) = payload.split_once(';') else {
                        return;
                    };
                    if uri.is_empty() {
                        sink.set_hyperlink(None);
                    } else if let Some(clean) = sanitize_osc_link(uri) {
                        sink.set_hyperlink(Some(&clean));
                    } else {
                        sink.set_hyperlink(None);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Removes control bytes and accepts only web URLs or safe normalized relative paths.
#[must_use]
pub fn sanitize_osc_link(input: &str) -> Option<String> {
    let cleaned: String = input.chars().filter(|value| !value.is_control()).collect();
    let value = cleaned.trim();
    if value.is_empty() || value.len() > 2048 || value.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let authority = value.split_once("://")?.1.split('/').next()?;
        if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
            return None;
        }
        return Some(value.to_owned());
    }
    if lower.contains("://")
        || value.contains(':')
        || value.starts_with('/')
        || value.starts_with('\\')
    {
        return None;
    }
    if value.contains('%') || value.contains('?') || value.contains('#') {
        return None;
    }
    let normalized = value.replace('\\', "/");
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            safe => parts.push(safe),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

#[inline]
fn printable_ascii_prefix(bytes: &[u8]) -> usize {
    let mut offset = 0;
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_ne_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        let non_printable = (word
            | word.wrapping_sub(0x2020_2020_2020_2020)
            | word.wrapping_add(0x0101_0101_0101_0101))
            & 0x8080_8080_8080_8080;
        if non_printable != 0 {
            let first_bad = chunk
                .iter()
                .position(|&byte| !(0x20..=0x7e).contains(&byte))
                .unwrap_or(chunk.len());
            return offset + first_bad;
        }
        offset += 8;
    }
    offset
        + chunks
            .remainder()
            .iter()
            .position(|&byte| !(0x20..=0x7e).contains(&byte))
            .unwrap_or(chunks.remainder().len())
}

fn parse_params(bytes: &[u8]) -> ([u16; 32], usize) {
    let mut params = [0; 32];
    let mut count = 1;
    let mut value = 0_u16;
    let mut has_digit = false;
    for byte in bytes.iter().copied() {
        match byte {
            b'0'..=b'9' => {
                has_digit = true;
                value = value
                    .saturating_mul(10)
                    .saturating_add(u16::from(byte - b'0'));
            }
            b';' if count < params.len() => {
                params[count - 1] = if has_digit { value } else { 0 };
                count += 1;
                value = 0;
                has_digit = false;
            }
            _ => {}
        }
    }
    params[count - 1] = if has_digit { value } else { 0 };
    (params, count)
}

fn parameter(params: &[u16; 32], count: usize, index: usize, default: u16) -> u16 {
    let value = params
        .get(index)
        .copied()
        .filter(|_| index < count)
        .unwrap_or(0);
    if value == 0 { default } else { value }
}

#[cfg(test)]
mod tests {
    use super::{VtParser, VtSink, printable_ascii_prefix};

    #[derive(Default)]
    struct MockSink {
        private_modes: Vec<(u16, bool)>,
        sgr: Vec<Vec<u16>>,
        erased_lines: Vec<u16>,
        cursors: Vec<(u16, u16)>,
    }

    impl VtSink for MockSink {
        fn print_ascii(&mut self, _: &[u8]) {}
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
        fn set_title(&mut self, _: &str) {}
        fn set_hyperlink(&mut self, _: Option<&str>) {}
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
}
