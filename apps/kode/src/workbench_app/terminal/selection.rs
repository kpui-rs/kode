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
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "used by selection drag hooks wired by Wave 7B Integration Owner"
        )
    )]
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
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn begin_drag(&mut self, pos: TermPos) -> CaptureRequest {
        self.anchor = Some(pos);
        self.head = Some(pos);
        self.dragging = true;
        self.capture = CaptureRequest::Start;
        CaptureRequest::Start
    }

    /// Advances the selection head while dragging; ignores stray moves after release.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
    pub(crate) fn update_drag(&mut self, pos: TermPos) -> CaptureRequest {
        if !self.dragging {
            return CaptureRequest::Keep;
        }
        self.head = Some(pos);
        self.capture = CaptureRequest::Keep;
        CaptureRequest::Keep
    }

    /// Finishes an active drag selection, clearing empty point clicks and releasing capture.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
    )]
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
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "wired by Wave 7B Integration Owner in popup menu host"
        )
    )]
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
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "used by active_selection wired by Wave 7B Integration Owner"
        )
    )]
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
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "wired by Wave 7B Integration Owner in clipboard copy"
        )
    )]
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
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "shared strict 2-col terminal coordinate helper")
)]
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
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "used by select_all wired by Wave 7B Integration Owner"
    )
)]
pub(crate) fn line_cell_width(line: &str) -> usize {
    let boundaries = compute_grapheme_boundaries(line);
    boundaries
        .windows(2)
        .map(|pair| cluster_cell_width(&line[pair[0]..pair[1]]))
        .sum()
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
