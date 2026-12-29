// @author kongweiguang
#![deny(unsafe_code)]

//! Word- and CJK-kinsoku-aware soft wrapping with continuation indent cap and
//! bidirectional `(line, seg_idx, rel_byte) <-> doc_byte` mapping.

mod rules;

pub use rules::{can_break_between, display_cell_width, is_wide_cjk, no_line_end, no_line_start};

use std::ops::Range;

/// Continuation indent cap denominator (`<= max_columns / 2`).
const MAX_INDENT_SHARE: usize = 2;

/// Computed soft-wrap breaks for a single logical line (excluding trailing line terminator).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WrappedLineBreaks {
    /// Strictly increasing UTF-8 byte offsets where continuation segments (1, 2, ...) begin.
    pub seg_starts: Vec<usize>,
    /// Display-cell indentation applied to continuation segments (`<= max_columns / 2`).
    pub continuation_indent_cells: usize,
    /// Total display cells of the unwrapped line.
    pub total_cells: usize,
}

impl WrappedLineBreaks {
    /// Returns the number of visual rows occupied by this logical line.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.seg_starts.len() + 1
    }

    /// Returns the zero-based visual segment index containing `rel_byte` in `O(log V)`.
    #[must_use]
    pub fn seg_of_byte(&self, rel_byte: usize) -> usize {
        self.seg_starts.partition_point(|&start| start <= rel_byte)
    }

    /// Returns the half-open UTF-8 byte range of visual segment `seg_idx`.
    #[must_use]
    pub fn range_of_seg(&self, seg_idx: usize, line_len: usize) -> Range<usize> {
        let start = if seg_idx == 0 {
            0
        } else {
            self.seg_starts
                .get(seg_idx - 1)
                .copied()
                .unwrap_or(line_len)
        };
        let end = self.seg_starts.get(seg_idx).copied().unwrap_or(line_len);
        start.min(line_len)..end.min(line_len)
    }

    /// Returns the continuation indent width in display cells for segment `seg_idx`.
    #[must_use]
    pub const fn indent_cells_of_seg(&self, seg_idx: usize) -> usize {
        if seg_idx == 0 {
            0
        } else {
            self.continuation_indent_cells
        }
    }
}

/// Computes word/CJK-kinsoku wrap breaks for one logical line at `max_columns`.
///
/// Mirrors `ref/winc`'s `text/wrap.rs` rules: prefers breaks after whitespace, code punctuation,
/// and around CJK wide characters while respecting line-start/line-end kinsoku prohibitions,
/// hard-breaks overlong words at character boundaries, and caps continuation indent at half width.
#[must_use]
pub fn compute_word_wrap_breaks(
    line: &str,
    max_columns: usize,
    tab_width: usize,
) -> WrappedLineBreaks {
    let width = max_columns.max(1);
    let tab = tab_width.max(1);
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    if chars.is_empty() {
        return WrappedLineBreaks::default();
    }

    let mut total_cells = 0_usize;
    for &(_, ch) in &chars {
        total_cells = total_cells.saturating_add(display_cell_width(ch, total_cells, tab));
    }
    if total_cells <= width {
        return WrappedLineBreaks {
            seg_starts: Vec::new(),
            continuation_indent_cells: 0,
            total_cells,
        };
    }

    let lead_chars = chars
        .iter()
        .take_while(|&&(_, ch)| ch == ' ' || ch == '\t')
        .count();
    let lead_cells = chars[..lead_chars]
        .iter()
        .fold(0_usize, |col, &(_, ch)| col + display_cell_width(ch, col, tab));
    let continuation_indent_cells = if lead_cells * MAX_INDENT_SHARE <= width {
        lead_cells
    } else {
        0
    };

    let mut seg_starts = Vec::new();
    let mut start_idx = 0_usize;
    while start_idx < chars.len() {
        let offset = if start_idx == 0 {
            0
        } else {
            continuation_indent_cells
        };
        let earliest_rel = if start_idx == 0 { lead_chars + 1 } else { 1 };
        let cut_rel = find_row_cut(&chars[start_idx..], offset, earliest_rel, width, tab);
        let Some(next_idx) = cut_rel.map(|rel| start_idx + rel) else {
            break;
        };
        if next_idx >= chars.len() || next_idx <= start_idx {
            break;
        }
        seg_starts.push(chars[next_idx].0);
        start_idx = next_idx;
    }

    WrappedLineBreaks {
        seg_starts,
        continuation_indent_cells,
        total_cells,
    }
}

/// Maps a line-relative document byte offset to `(seg_idx, seg_rel_byte)` in `O(log V)`.
#[must_use]
pub fn doc_byte_to_visual(
    line: &str,
    breaks: &WrappedLineBreaks,
    rel_byte: usize,
) -> (usize, usize) {
    let clamped = clamp_char_boundary(line, rel_byte);
    let seg_idx = breaks.seg_of_byte(clamped);
    let range = breaks.range_of_seg(seg_idx, line.len());
    (seg_idx, clamped.saturating_sub(range.start))
}

/// Maps `(seg_idx, seg_rel_byte)` back to a valid UTF-8 line-relative document byte offset.
#[must_use]
pub fn visual_to_doc_byte(
    line: &str,
    breaks: &WrappedLineBreaks,
    seg_idx: usize,
    seg_rel_byte: usize,
) -> usize {
    let clamped_seg = seg_idx.min(breaks.rows().saturating_sub(1));
    let range = breaks.range_of_seg(clamped_seg, line.len());
    let candidate = range.start.saturating_add(seg_rel_byte).min(range.end);
    clamp_char_boundary(line, candidate)
}

/// Maps a line-relative byte offset to `(seg_idx, display_col_in_seg)`.
#[must_use]
pub fn doc_byte_to_visual_col(
    line: &str,
    breaks: &WrappedLineBreaks,
    rel_byte: usize,
    tab_width: usize,
) -> (usize, usize) {
    let tab = tab_width.max(1);
    let clamped = clamp_char_boundary(line, rel_byte);
    let seg_idx = breaks.seg_of_byte(clamped);
    let range = breaks.range_of_seg(seg_idx, line.len());
    let mut col = breaks.indent_cells_of_seg(seg_idx);
    for ch in line[range.start..clamped].chars() {
        col += display_cell_width(ch, col, tab);
    }
    (seg_idx, col)
}

/// Maps `(seg_idx, target_col)` back to the nearest valid UTF-8 line-relative byte offset.
#[must_use]
pub fn visual_col_to_doc_byte(
    line: &str,
    breaks: &WrappedLineBreaks,
    seg_idx: usize,
    target_col: usize,
    tab_width: usize,
) -> usize {
    let tab = tab_width.max(1);
    let clamped_seg = seg_idx.min(breaks.rows().saturating_sub(1));
    let range = breaks.range_of_seg(clamped_seg, line.len());
    let mut col = breaks.indent_cells_of_seg(clamped_seg);
    let mut best = range.start;
    for (rel, ch) in line[range.start..range.end].char_indices() {
        let w = display_cell_width(ch, col, tab);
        if col + w > target_col {
            return if target_col.saturating_sub(col) * 2 >= w {
                range.start + rel + ch.len_utf8()
            } else {
                range.start + rel
            };
        }
        col += w;
        best = range.start + rel + ch.len_utf8();
    }
    best
}

/// Moves a document caret vertically by `delta_rows` visual wrapped rows while preserving `goal_col`.
#[must_use]
pub fn move_visual_vertical(
    text: &str,
    caret_byte: usize,
    delta_rows: isize,
    goal_col: Option<usize>,
    max_columns: usize,
    tab_width: usize,
) -> (usize, usize) {
    let lines = split_line_spans(text);
    if lines.is_empty() {
        return (0, 0);
    }
    let clamped = clamp_char_boundary(text, caret_byte);
    let cur_line_idx = lines
        .iter()
        .position(|&(start, end)| clamped <= end || start == clamped)
        .unwrap_or(lines.len() - 1);
    let cur_range = lines[cur_line_idx];
    let cur_text = &text[cur_range.0..cur_range.1];
    let cur_breaks = compute_word_wrap_breaks(cur_text, max_columns, tab_width);
    let (cur_seg, cur_col) = doc_byte_to_visual_col(
        cur_text,
        &cur_breaks,
        clamped.saturating_sub(cur_range.0),
        tab_width,
    );
    let preserved_col = goal_col.unwrap_or(cur_col);
    if delta_rows == 0 {
        return (clamped, preserved_col);
    }

    let mut line_idx = cur_line_idx;
    let mut seg_idx = cur_seg;
    let mut remaining = delta_rows;
    let mut breaks = cur_breaks;
    while remaining != 0 {
        if remaining > 0 {
            if seg_idx + 1 < breaks.rows() {
                seg_idx += 1;
            } else if line_idx + 1 < lines.len() {
                line_idx += 1;
                let (s, e) = lines[line_idx];
                breaks = compute_word_wrap_breaks(&text[s..e], max_columns, tab_width);
                seg_idx = 0;
            } else {
                break;
            }
            remaining -= 1;
        } else {
            if seg_idx > 0 {
                seg_idx -= 1;
            } else if line_idx > 0 {
                line_idx -= 1;
                let (s, e) = lines[line_idx];
                breaks = compute_word_wrap_breaks(&text[s..e], max_columns, tab_width);
                seg_idx = breaks.rows().saturating_sub(1);
            } else {
                break;
            }
            remaining += 1;
        }
    }

    let (line_start, line_end) = lines[line_idx];
    let rel_byte = visual_col_to_doc_byte(
        &text[line_start..line_end],
        &breaks,
        seg_idx,
        preserved_col,
        tab_width,
    );
    (line_start + rel_byte, preserved_col)
}

/// Target edge for visual-segment Home/End motion inside a wrapped logical line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrappedEdge {
    /// Segment start, toggling between first non-whitespace and column 0 on segment 0.
    SmartHome,
    /// Strict byte start of the active visual segment.
    HardHome,
    /// Byte end of the active visual segment.
    End,
}

/// Computes visual-segment Home/End target byte offset inside one logical line.
#[must_use]
pub fn wrapped_home_end(
    line: &str,
    breaks: &WrappedLineBreaks,
    rel_byte: usize,
    edge: WrappedEdge,
) -> usize {
    let clamped = clamp_char_boundary(line, rel_byte);
    let seg_idx = breaks.seg_of_byte(clamped);
    let range = breaks.range_of_seg(seg_idx, line.len());
    match edge {
        WrappedEdge::End => range.end,
        WrappedEdge::HardHome => range.start,
        WrappedEdge::SmartHome => {
            if seg_idx == 0 {
                let indent = line[range.start..range.end]
                    .bytes()
                    .take_while(|&b| b == b' ' || b == b'\t')
                    .count();
                let first_non_ws = range.start + indent;
                if clamped != first_non_ws {
                    return first_non_ws;
                }
            }
            range.start
        }
    }
}

fn find_row_cut(
    chars: &[(usize, char)],
    offset: usize,
    earliest_rel: usize,
    width: usize,
    tab: usize,
) -> Option<usize> {
    let mut cell = offset;
    let mut end = 0_usize;
    let mut fits = 0_usize;
    while end < chars.len() {
        let w = display_cell_width(chars[end].1, cell, tab);
        if cell + w > width && end > 0 {
            break;
        }
        cell += w;
        end += 1;
        if cell <= width {
            fits = end;
        }
    }
    if end >= chars.len() {
        return None;
    }
    if matches!(chars[end].1, ' ' | '\t') {
        let mut after_ws = end;
        while after_ws < chars.len() && matches!(chars[after_ws].1, ' ' | '\t') {
            after_ws += 1;
        }
        return (after_ws < chars.len()).then_some(after_ws);
    }
    let earliest = earliest_rel.min(end);
    let mut cut = fits.clamp(earliest, end);
    while cut > earliest && !can_break_between(chars[cut - 1].1, chars[cut].1) {
        cut -= 1;
    }
    if cut > 0 && can_break_between(chars[cut - 1].1, chars[cut].1) {
        Some(cut)
    } else {
        // Hard-break an overlong unbreakable word at the exact character limit.
        Some(end.max(1))
    }
}

fn split_line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0_usize;
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            let end = if idx > start && text.as_bytes()[idx - 1] == b'\r' {
                idx - 1
            } else {
                idx
            };
            spans.push((start, end));
            start = idx + 1;
        }
    }
    let end = if text.len() > start && text.as_bytes()[text.len() - 1] == b'\r' {
        text.len() - 1
    } else {
        text.len()
    };
    spans.push((start, end));
    spans
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}
