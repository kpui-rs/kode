// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal mouse selection, wide-character-safe clipboard extraction,
//! bracketed-paste framing (`DEC ?2004`), and output snap-to-bottom scroll state.

use crate::{TERM_ATTR_WIDE_SPACER, TermCell};

/// Bracketed-paste opening CSI marker (`ESC [ 200 ~`).
pub const BRACKETED_PASTE_START: &[u8] = b"\x1b[200~";
/// Bracketed-paste closing CSI marker (`ESC [ 201 ~`).
pub const BRACKETED_PASTE_END: &[u8] = b"\x1b[201~";

/// Row-major cell coordinate inside a terminal viewport + scrollback view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TerminalPos {
    pub row: usize,
    pub col: usize,
}

impl TerminalPos {
    /// Constructs a new `(row, col)` terminal coordinate.
    #[must_use]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Directed mouse drag selection covering `[anchor, head]` inclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalSelection {
    pub anchor: TerminalPos,
    pub head: TerminalPos,
}

impl TerminalSelection {
    /// Creates a collapsed selection at `pos`.
    #[must_use]
    pub const fn collapsed(pos: TerminalPos) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    /// Creates a selection spanning from `anchor` to `head`.
    #[must_use]
    pub const fn new(anchor: TerminalPos, head: TerminalPos) -> Self {
        Self { anchor, head }
    }

    /// Returns `(start, end)` ordered row-major regardless of drag direction.
    #[must_use]
    pub fn normalized(self) -> (TerminalPos, TerminalPos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// Returns `true` when both endpoints coincide on the same cell.
    #[must_use]
    pub fn is_collapsed(self) -> bool {
        self.anchor == self.head
    }

    /// Returns `true` when `(row, col)` lies inside the normalized inclusive span.
    #[must_use]
    pub fn contains(self, row: usize, col: usize) -> bool {
        let (start, end) = self.normalized();
        let pos = TerminalPos::new(row, col);
        pos >= start && pos <= end
    }
}

/// Extracts clipboard text for `selection` across `rows`, skipping trailing
/// `TERM_ATTR_WIDE_SPACER` cells so CJK and Emoji copy without phantom spaces.
///
/// Trailing blank padding on each selected line is trimmed while explicit line
/// breaks between rows are preserved. High-bit grapheme cluster cells require
/// a sidecar table and are currently skipped until UI wiring supplies one.
#[must_use]
pub fn extract_selection_text(rows: &[&[TermCell]], selection: TerminalSelection) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let (start, end) = selection.normalized();
    if start.row >= rows.len() {
        return String::new();
    }
    let last_row = end.row.min(rows.len() - 1);
    let mut out = String::new();
    for (row_idx, row_cells) in rows
        .iter()
        .enumerate()
        .take(last_row + 1)
        .skip(start.row)
    {
        if row_idx > start.row {
            out.push('\n');
        }
        if row_cells.is_empty() {
            continue;
        }
        let col_start = if row_idx == start.row { start.col } else { 0 };
        let col_end = if row_idx == end.row {
            end.col.min(row_cells.len() - 1)
        } else {
            row_cells.len() - 1
        };
        if col_start > col_end || col_start >= row_cells.len() {
            continue;
        }
        let mut line = String::new();
        for &cell in &row_cells[col_start..=col_end] {
            if cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0 {
                continue;
            }
            if cell.scalar_or_cluster_id & 0x8000_0000 != 0 {
                continue;
            }
            if let Some(ch) = char::from_u32(cell.scalar_or_cluster_id) {
                line.push(ch);
            }
        }
        out.push_str(line.trim_end_matches(' '));
    }
    out
}

/// Encodes pasted clipboard text for transmission to a PTY transport.
///
/// Normalizes Windows CRLF (`\r\n`) sequences to `\r` in both modes. When `bracketed` is `true`
/// (`DEC ?2004h`), recursively strips any embedded closing `ESC [ 201 ~` marker before normalizing
/// line endings and wrapping with `ESC [ 200 ~ ... ESC [ 201 ~` so untrusted clipboard text cannot
/// escape bracketed paste mode.
#[must_use]
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    if !bracketed {
        return normalize_crlf(text.as_bytes());
    }
    let sanitized = normalize_crlf(&strip_subslice(text.as_bytes(), BRACKETED_PASTE_END));
    let mut out = Vec::with_capacity(
        BRACKETED_PASTE_START.len() + sanitized.len() + BRACKETED_PASTE_END.len(),
    );
    out.extend_from_slice(BRACKETED_PASTE_START);
    out.extend_from_slice(&sanitized);
    out.extend_from_slice(BRACKETED_PASTE_END);
    out
}

/// Returns `true` for smart terminal word delimiters (whitespace, control characters, quotes,
/// brackets, and shell separators) while keeping paths, identifiers, URLs, and flags intact.
#[must_use]
pub fn is_terminal_word_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || ch.is_control()
        || matches!(
            ch,
            '"' | '\''
                | '`'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | ','
                | ';'
                | '|'
                | '&'
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellWordClass {
    Whitespace,
    Delimiter,
    Word,
}

fn cell_word_class(cell: TermCell) -> CellWordClass {
    if cell.scalar_or_cluster_id & 0x8000_0000 != 0 {
        return CellWordClass::Word;
    }
    match char::from_u32(cell.scalar_or_cluster_id) {
        Some(ch) if ch.is_whitespace() || ch.is_control() => CellWordClass::Whitespace,
        Some(ch) if is_terminal_word_delimiter(ch) => CellWordClass::Delimiter,
        Some(_) => CellWordClass::Word,
        None => CellWordClass::Whitespace,
    }
}

/// Computes the inclusive cell selection covering the word/token at `(row, col)` in `row_cells`.
///
/// Steps left from a trailing `TERM_ATTR_WIDE_SPACER` onto its lead cell so double-clicking either
/// half of a double-width character selects the entire surrounding token. Returns `None` for empty
/// rows or whitespace cells.
#[must_use]
pub fn word_selection_span(
    row_cells: &[TermCell],
    row: usize,
    col: usize,
) -> Option<TerminalSelection> {
    if row_cells.is_empty() {
        return None;
    }
    let mut hit = col.min(row_cells.len() - 1);
    if row_cells[hit].attr_flags & TERM_ATTR_WIDE_SPACER != 0 && hit > 0 {
        hit -= 1;
    }
    let target_class = cell_word_class(row_cells[hit]);
    if target_class == CellWordClass::Whitespace {
        return None;
    }
    let mut left = hit;
    while left > 0 {
        let mut prev = left - 1;
        if row_cells[prev].attr_flags & TERM_ATTR_WIDE_SPACER != 0 && prev > 0 {
            prev -= 1;
        }
        if cell_word_class(row_cells[prev]) != target_class {
            break;
        }
        left = prev;
    }
    let mut right = hit;
    if right + 1 < row_cells.len() && row_cells[right + 1].attr_flags & TERM_ATTR_WIDE_SPACER != 0 {
        right += 1;
    }
    while right + 1 < row_cells.len() {
        let next = right + 1;
        if cell_word_class(row_cells[next]) != target_class {
            break;
        }
        right = next;
        if right + 1 < row_cells.len()
            && row_cells[right + 1].attr_flags & TERM_ATTR_WIDE_SPACER != 0
        {
            right += 1;
        }
    }
    Some(TerminalSelection::new(
        TerminalPos::new(row, left),
        TerminalPos::new(row, right),
    ))
}

/// Computes the inclusive cell selection covering the entire non-blank logical line at `row`.
///
/// Preserves trailing `TERM_ATTR_WIDE_SPACER` cells belonging to a final wide character while
/// trimming unused blank cell padding. Returns `None` when the row contains only blank spaces.
#[must_use]
pub fn line_selection_span(row_cells: &[TermCell], row: usize) -> Option<TerminalSelection> {
    let last_col = row_cells.iter().rposition(|cell| {
        cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0
            || cell.scalar_or_cluster_id & 0x8000_0000 != 0
            || cell.scalar_or_cluster_id != u32::from(b' ')
    })?;
    Some(TerminalSelection::new(
        TerminalPos::new(row, 0),
        TerminalPos::new(row, last_col),
    ))
}

/// Tracks viewport scrollback offset and snap-to-bottom behavior on live output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportScrollState {
    scrollback_len: usize,
    offset_from_bottom: usize,
    snap_on_output: bool,
}

impl Default for ViewportScrollState {
    fn default() -> Self {
        Self::new(true)
    }
}

impl ViewportScrollState {
    /// Creates a scroll state starting pinned to the bottom edge.
    #[must_use]
    pub const fn new(snap_on_output: bool) -> Self {
        Self {
            scrollback_len: 0,
            offset_from_bottom: 0,
            snap_on_output,
        }
    }

    /// Returns the number of rows currently scrolled upward from the live bottom.
    #[must_use]
    pub const fn offset_from_bottom(&self) -> usize {
        self.offset_from_bottom
    }

    /// Returns `true` when the viewport is pinned to the live bottom row.
    #[must_use]
    pub const fn is_at_bottom(&self) -> bool {
        self.offset_from_bottom == 0
    }

    /// Scrolls upward into scrollback history, clamped to `scrollback_len`.
    pub fn scroll_up(&mut self, lines: usize) {
        self.offset_from_bottom = self
            .offset_from_bottom
            .saturating_add(lines)
            .min(self.scrollback_len);
    }

    /// Scrolls downward toward the live bottom edge, clamped to `0`.
    pub fn scroll_down(&mut self, lines: usize) {
        self.offset_from_bottom = self.offset_from_bottom.saturating_sub(lines);
    }

    /// Snaps immediately to the live bottom row.
    pub fn scroll_to_bottom(&mut self) {
        self.offset_from_bottom = 0;
    }

    /// Updates `scrollback_len` when new output lines arrive.
    ///
    /// When `snap_on_output` is `true`, jumps immediately back to the live bottom
    /// row (`offset_from_bottom = 0`). When `false`, shifts `offset_from_bottom`
    /// by `added_lines` so historical lines stay visually pinned while scrolled up.
    pub fn on_lines_appended(&mut self, added_lines: usize, new_scrollback_len: usize) {
        self.scrollback_len = new_scrollback_len;
        if self.offset_from_bottom == 0 {
            return;
        }
        if self.snap_on_output {
            self.offset_from_bottom = 0;
        } else {
            self.offset_from_bottom = self
                .offset_from_bottom
                .saturating_add(added_lines)
                .min(self.scrollback_len);
        }
    }

    /// Forces the viewport to follow new output on explicit user input (e.g., pressing Enter).
    pub fn snap_on_user_input(&mut self) {
        self.offset_from_bottom = 0;
    }
}

/// Normalizes Windows CRLF (`\r\n`) line endings to bare `\r` for PTY input delivery.
fn normalize_crlf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'\r' && idx + 1 < bytes.len() && bytes[idx + 1] == b'\n' {
            out.push(b'\r');
            idx += 2;
        } else {
            out.push(bytes[idx]);
            idx += 1;
        }
    }
    out
}

/// Repeatedly removes all occurrences of `needle` until no nested sequence can
/// reform a live marker (e.g., `\x1b[20\x1b[201~1~` -> empty).
fn strip_subslice(haystack: &[u8], needle: &[u8]) -> Vec<u8> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return haystack.to_vec();
    }
    let mut current = haystack.to_vec();
    loop {
        let mut next = Vec::with_capacity(current.len());
        let mut idx = 0;
        let mut removed = false;
        while idx < current.len() {
            if current[idx..].starts_with(needle) {
                idx += needle.len();
                removed = true;
            } else {
                next.push(current[idx]);
                idx += 1;
            }
        }
        if !removed {
            return next;
        }
        current = next;
    }
}

#[cfg(test)]
mod tests;
