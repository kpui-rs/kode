// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal mouse drag-select state machine and Unicode-safe text extraction.

use kpui::prelude::CaptureRequest;
use kpui::types::text_span::compute_grapheme_boundaries;

use super::mirror::TermScreenMirror;

/// Cell coordinate inside a mirrored terminal buffer (`row` is absolute across scrollback + screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TermPos {
    pub(crate) row: usize,
    pub(crate) col: usize,
}

impl TermPos {
    /// Creates an absolute terminal grid coordinate.
    pub(crate) const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Mouse drag-selection state machine carrying pointer capture intent and anchor/head coordinates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerminalSelection {
    anchor: Option<TermPos>,
    head: Option<TermPos>,
    dragging: bool,
    capture: CaptureRequest,
}

impl TerminalSelection {
    /// Starts with no active selection and no pointer capture held.
    pub(crate) const fn new() -> Self {
        Self {
            anchor: None,
            head: None,
            dragging: false,
            capture: CaptureRequest::Keep,
        }
    }

    /// Begins a pointer drag selection at `pos`, requesting pointer capture.
    pub(crate) fn begin_drag(&mut self, pos: TermPos) -> CaptureRequest {
        self.anchor = Some(pos);
        self.head = Some(pos);
        self.dragging = true;
        self.capture = CaptureRequest::Start;
        CaptureRequest::Start
    }

    /// Advances the selection head while dragging; ignores stray moves after release.
    pub(crate) fn update_drag(&mut self, pos: TermPos) -> CaptureRequest {
        if !self.dragging {
            return CaptureRequest::Keep;
        }
        self.head = Some(pos);
        self.capture = CaptureRequest::Keep;
        CaptureRequest::Keep
    }

    /// Finishes an active drag selection, clearing empty point clicks and releasing capture.
    pub(crate) fn end_drag(&mut self, pos: TermPos) -> CaptureRequest {
        if !self.dragging {
            return CaptureRequest::Keep;
        }
        self.head = Some(pos);
        self.dragging = false;
        if self.anchor == self.head {
            self.anchor = None;
            self.head = None;
        }
        self.capture = CaptureRequest::Release;
        CaptureRequest::Release
    }

    /// Clears the selection range and releases capture when active (resize, alt-screen, clear).
    pub(crate) fn clear(&mut self) -> CaptureRequest {
        let was_dragging = self.dragging;
        self.anchor = None;
        self.head = None;
        self.dragging = false;
        let request = if was_dragging {
            CaptureRequest::Release
        } else {
            CaptureRequest::Keep
        };
        self.capture = request;
        request
    }

    /// Selects the entire retained scrollback and active screen buffer.
    #[cfg(test)]
    pub(crate) fn select_all(&mut self, mirror: &TermScreenMirror) -> bool {
        let total = mirror.total_lines();
        if total == 0 {
            self.clear();
            return false;
        }
        let last_row = total - 1;
        let end_col = mirror.line_at(last_row).map_or(0, line_cell_width);
        if last_row == 0 && end_col == 0 {
            self.clear();
            return false;
        }
        self.anchor = Some(TermPos::new(0, 0));
        self.head = Some(TermPos::new(last_row, end_col));
        self.dragging = false;
        self.capture = CaptureRequest::Keep;
        true
    }

    /// Returns whether a non-empty selection range is currently active.
    pub(crate) fn is_active(&self) -> bool {
        self.normalized_range().is_some()
    }

    /// Returns the most recent pointer capture transition requested by this selection.
    #[cfg(test)]
    pub(crate) const fn capture_state(&self) -> CaptureRequest {
        self.capture
    }

    /// Returns the ordered `(start, end)` selection span, or `None` when empty.
    pub(crate) fn normalized_range(&self) -> Option<(TermPos, TermPos)> {
        let (anchor, head) = (self.anchor?, self.head?);
        if anchor == head {
            None
        } else if anchor < head {
            Some((anchor, head))
        } else {
            Some((head, anchor))
        }
    }

    /// Maps the selection portion intersecting `abs_row` to a grapheme-aligned UTF-8 byte range.
    pub(crate) fn row_byte_range(&self, abs_row: usize, line: &str) -> Option<(usize, usize)> {
        let (start, end) = self.normalized_range()?;
        if abs_row < start.row || abs_row > end.row || line.is_empty() {
            return None;
        }
        let start_col = if abs_row == start.row { start.col } else { 0 };
        let end_col = if abs_row == end.row {
            end.col
        } else {
            usize::MAX
        };
        if end_col <= start_col {
            return None;
        }
        cell_cols_to_byte_range(line, start_col, end_col)
    }

    /// Extracts the selected Unicode text from `mirror`, joining wrapped/multi-row spans with `\n`.
    pub(crate) fn selected_text(&self, mirror: &TermScreenMirror) -> Option<String> {
        let (start, end) = self.normalized_range()?;
        let total = mirror.total_lines();
        if total == 0 || start.row >= total {
            return None;
        }
        let last_row = end.row.min(total - 1);
        let mut out = String::new();
        for abs_row in start.row..=last_row {
            if abs_row > start.row {
                out.push('\n');
            }
            let Some(line) = mirror.line_at(abs_row) else {
                continue;
            };
            if let Some((b_start, b_end)) = self.row_byte_range(abs_row, line) {
                out.push_str(&line[b_start..b_end]);
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// Converts a half-open terminal cell column span `[start_col, end_col)` to UTF-8 byte offsets.
///
/// Always aligns to full Unicode grapheme cluster boundaries so wide CJK glyphs and combining
/// sequences are never split.
pub(crate) fn cell_cols_to_byte_range(
    line: &str,
    start_col: usize,
    end_col: usize,
) -> Option<(usize, usize)> {
    if line.is_empty() || end_col <= start_col {
        return None;
    }
    let boundaries = compute_grapheme_boundaries(line);
    let mut col = 0_usize;
    let mut byte_start = None;
    let mut byte_end = 0_usize;

    for pair in boundaries.windows(2) {
        let cluster_start = pair[0];
        let cluster_end = pair[1];
        let width = cluster_cell_width(&line[cluster_start..cluster_end]);
        let next_col = col.saturating_add(width);
        let overlaps = next_col > start_col && col < end_col;
        if overlaps {
            if byte_start.is_none() {
                byte_start = Some(cluster_start);
            }
            byte_end = cluster_end;
        }
        col = next_col;
        if col >= end_col {
            break;
        }
    }

    let start = byte_start?;
    (byte_end > start).then_some((start, byte_end))
}

/// Converts a UTF-8 byte offset within `line` into its grapheme-aware terminal cell column.
pub(crate) fn byte_offset_to_cell_col(line: &str, byte_offset: usize) -> usize {
    if line.is_empty() || byte_offset == 0 {
        return 0;
    }
    let target = byte_offset.min(line.len());
    let boundaries = compute_grapheme_boundaries(line);
    let mut col = 0_usize;
    for pair in boundaries.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if target <= start {
            break;
        }
        col = col.saturating_add(cluster_cell_width(&line[start..end]));
        if target < end {
            break;
        }
    }
    col
}

/// Returns the strict monospace logical-pixel X coordinate for `byte_offset` in `line`,
/// forcing exact `2.0 * cell_w` advance for wide CJK/fullwidth/emoji grapheme clusters.
#[cfg(test)]
#[must_use]
pub(crate) fn terminal_col_x_px(line: &str, byte_offset: usize, cell_w: f32) -> f32 {
    let safe_w = if cell_w.is_finite() && cell_w > 0.0 {
        cell_w
    } else {
        0.0
    };
    byte_offset_to_cell_col(line, byte_offset) as f32 * safe_w
}

/// Computes the total terminal cell column width of `line`.
pub(crate) fn line_cell_width(line: &str) -> usize {
    let boundaries = compute_grapheme_boundaries(line);
    boundaries
        .windows(2)
        .map(|pair| cluster_cell_width(&line[pair[0]..pair[1]]))
        .sum()
}

/// Multi-click interval matching native desktop double- and triple-click detection.
pub(super) const MULTI_CLICK_WINDOW: std::time::Duration = std::time::Duration::from_millis(400);

/// Advances click count for single (1), double-click word (2), and triple-click line (3) gestures.
pub(super) fn next_click_count<Id: PartialEq>(
    prev: Option<(Id, usize, usize, u8, std::time::Instant)>,
    target: Id,
    abs_row: usize,
    col: usize,
    now: std::time::Instant,
) -> u8 {
    let Some((prev_id, prev_row, prev_col, prev_count, at)) = prev else {
        return 1;
    };
    if prev_id != target || prev_row != abs_row || now.duration_since(at) > MULTI_CLICK_WINDOW {
        return 1;
    }
    match prev_count {
        1 if prev_col == col => 2,
        2 => 3,
        _ => 1,
    }
}

/// Computes the half-open cell-column span of the token at `target_col` inside `line`.
///
/// Reuses `kode_terminal::is_terminal_word_delimiter` so paths, identifiers, URLs, and CLI flags
/// stay intact on double-click while whitespace, quotes, brackets, and separators split tokens.
pub(super) fn word_cell_span_at(line: &str, target_col: usize) -> Option<(usize, usize)> {
    if line.is_empty() {
        return None;
    }
    let mut cells: Vec<(usize, usize, char)> = Vec::new();
    let mut col = 0_usize;
    for ch in line.chars() {
        let mut buf = [0_u8; 4];
        let w = cluster_cell_width(ch.encode_utf8(&mut buf));
        cells.push((col, col.saturating_add(w.max(1)), ch));
        col = col.saturating_add(w);
    }
    let hit_idx = cells
        .iter()
        .position(|&(s, e, _)| target_col >= s && target_col < e)
        .or_else(|| cells.len().checked_sub(1))?;
    let hit_ch = cells[hit_idx].2;
    if hit_ch.is_whitespace() || hit_ch.is_control() {
        return None;
    }
    let is_delim = kode_terminal::is_terminal_word_delimiter(hit_ch);
    let matches_class = |ch: char| {
        !ch.is_whitespace()
            && !ch.is_control()
            && kode_terminal::is_terminal_word_delimiter(ch) == is_delim
    };
    let mut left = hit_idx;
    while left > 0 && matches_class(cells[left - 1].2) {
        left -= 1;
    }
    let mut right = hit_idx;
    while right + 1 < cells.len() && matches_class(cells[right + 1].2) {
        right += 1;
    }
    Some((cells[left].0, cells[right].1))
}

/// Computes the half-open cell-column span covering the non-blank logical line.
pub(super) fn line_cell_span(line: &str) -> Option<(usize, usize)> {
    let trimmed = line.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    Some((0, line_cell_width(trimmed)))
}

/// Computes the cell display width of one Unicode grapheme cluster.
pub(crate) fn cluster_cell_width(cluster: &str) -> usize {
    cluster.chars().map(char_cell_width).max().unwrap_or(0)
}

/// Computes terminal cell display width matching `kode_terminal::grid::cells`.
fn char_cell_width(value: char) -> usize {
    let code = value as u32;
    if matches!(
        code,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE20..=0xFE2F
            | 0xFE00..=0xFE0F
            | 0xE0100..=0xE01EF
            | 0x1F3FB..=0x1F3FF
            | 0xE0020..=0xE007F
    ) || value == '\u{200d}'
    {
        return 0;
    }
    if code <= 0x7F {
        return 1;
    }
    if matches!(
        code,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    ) {
        2
    } else {
        1
    }
}
