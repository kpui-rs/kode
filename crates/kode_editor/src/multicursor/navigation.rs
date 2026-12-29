// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-cursor toggling, vertical cursor placement, line-end splitting, and column selection.

use super::{CursorRange, MAX_MULTI_CURSORS, SelectionSet};

impl SelectionSet {
    /// `Alt+Click`: removes an existing selection covering `offset` (inclusive) when more than
    /// one cursor exists, or adds a new collapsed caret at `offset` as primary.
    pub fn toggle_cursor(&mut self, offset: usize) -> bool {
        if let Some(pos) = self
            .selections
            .iter()
            .position(|c| c.start() <= offset && offset <= c.end())
        {
            if self.selections.len() == 1 {
                return false;
            }
            self.push_undo();
            self.selections.remove(pos);
            if pos < self.primary_idx || (pos == self.primary_idx && pos > 0) {
                self.primary_idx -= 1;
            }
            self.primary_idx = self.primary_idx.min(self.selections.len() - 1);
            return true;
        }
        let _ = self.add_range(offset, offset);
        true
    }

    /// `Ctrl+Alt+Up/Down`: adds a caret one line above or below the topmost/bottommost cursor
    /// while preserving its target display column via `preferred_x_px`.
    pub fn add_cursor_vertically(&mut self, text: &str, down: bool, tab_width: usize) -> bool {
        if self.selections.is_empty() || self.selections.len() >= MAX_MULTI_CURSORS {
            return false;
        }
        let tab = tab_width.max(1);
        let lines = line_spans(text);
        if lines.is_empty() {
            return false;
        }
        let source = if down {
            self.selections[self.selections.len() - 1]
        } else {
            self.selections[0]
        };
        let src_byte = clamp_char_boundary(text, source.head);
        let cur_line = lines
            .iter()
            .position(|&(s, e)| src_byte <= e || s == src_byte)
            .unwrap_or(lines.len() - 1);
        let target_line = if down {
            cur_line.checked_add(1).filter(|&l| l < lines.len())
        } else {
            cur_line.checked_sub(1)
        };
        let Some(target_line) = target_line else {
            return false;
        };
        let (cur_s, _) = lines[cur_line];
        let goal_col = source
            .preferred_x_px
            .filter(|x| x.is_finite() && *x >= 0.0)
            .map_or_else(
                || display_col_at(&text[cur_s..src_byte], tab),
                |x| x.round() as usize,
            );
        let (dst_s, dst_e) = lines[target_line];
        let dst_byte = dst_s + byte_at_display_col(&text[dst_s..dst_e], goal_col, tab);
        self.push_undo();
        let id = self.alloc_id();
        self.selections.push(CursorRange {
            id,
            anchor: dst_byte,
            head: dst_byte,
            preferred_x_px: Some(goal_col as f32),
        });
        self.normalize(id);
        true
    }

    /// `Shift+Alt+I`: places a caret at the end of every line covered by any active selection.
    ///
    /// A multi-line selection ending at column 0 excludes that trailing line.
    pub fn add_cursors_to_line_ends(&mut self, text: &str) -> usize {
        let lines = line_spans(text);
        if lines.is_empty() {
            return self.len();
        }
        let mut cursors = Vec::new();
        for selection in &self.selections {
            let start = clamp_char_boundary(text, selection.start());
            let end = clamp_char_boundary(text, selection.end());
            let first = lines
                .iter()
                .position(|&(_, e)| start <= e)
                .unwrap_or(lines.len() - 1);
            let last = lines
                .iter()
                .position(|&(_, e)| end <= e)
                .unwrap_or(lines.len() - 1);
            for &(_, le) in &lines[first..last] {
                if cursors.len() >= MAX_MULTI_CURSORS {
                    break;
                }
                cursors.push((le, le));
            }
            if cursors.len() < MAX_MULTI_CURSORS && (first == last || end > lines[last].0) {
                cursors.push((end, end));
            }
        }
        if cursors.is_empty() {
            return self.len();
        }
        self.push_undo();
        let primary_hint = cursors.len() - 1;
        let fresh = Self::from_ranges(cursors, primary_hint);
        self.selections = fresh.selections;
        self.primary_idx = fresh.primary_idx;
        self.next_id = fresh.next_id;
        self.selections.len()
    }

    /// Alias matching `ref/winc`'s `select_columns` rectangular selection entry point.
    pub fn select_columns(
        &mut self,
        text: &str,
        start_line: usize,
        end_line: usize,
        anchor_col_chars: usize,
        head_col_chars: usize,
    ) -> usize {
        self.column_box_select(text, start_line, end_line, anchor_col_chars, head_col_chars)
    }
}

fn line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0_usize;
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let end = if idx > start && bytes[idx - 1] == b'\r' {
                idx - 1
            } else {
                idx
            };
            spans.push((start, end));
            start = idx + 1;
        }
    }
    let end = if text.len() > start && bytes[text.len() - 1] == b'\r' {
        text.len() - 1
    } else {
        text.len()
    };
    spans.push((start, end));
    spans
}

fn display_col_at(slice: &str, tab_width: usize) -> usize {
    let mut col = 0_usize;
    for ch in slice.chars() {
        col += crate::view::word_wrap::display_cell_width(ch, col, tab_width);
    }
    col
}

fn byte_at_display_col(line: &str, target_col: usize, tab_width: usize) -> usize {
    let mut col = 0_usize;
    let mut last_byte = 0_usize;
    for (idx, ch) in line.char_indices() {
        let w = crate::view::word_wrap::display_cell_width(ch, col, tab_width);
        if col + w > target_col {
            return idx;
        }
        col += w;
        last_byte = idx + ch.len_utf8();
    }
    last_byte
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}
