// @author kongweiguang

//! Printable text fast paths, wide cells, grapheme epochs, and cell replacement.

use super::{CLUSTER_MARK, TermGrid};
use crate::grid::screen::cell_has_metadata;
use crate::{TERM_ATTR_WIDE_LEAD, TERM_ATTR_WIDE_SPACER, TermCell};

impl TermGrid {
    /// Writes a printable run directly while preserving lazy blank-row allocation.
    pub(super) fn print_ascii_run(&mut self, bytes: &[u8]) {
        let mut offset = 0;
        while offset < bytes.len() {
            if self.cursor().wrap_pending {
                let row = self.cursor().row;
                if let Some(wrapped) = self.wrap_flags_mut().get_mut(row) {
                    *wrapped = true;
                }
                self.cursor_mut().col = 0;
                self.line_feed_inner();
            }
            let row = self.cursor().row;
            let col = self.cursor().col;
            let available = self.cols - col;
            let count = available.min(bytes.len() - offset);
            let physical = self.row_index(row);
            let full_overwrite = col == 0 && count == self.cols;
            let pending = if self.alternate_active {
                self.alternate_blank_pending[physical]
            } else {
                self.primary_blank_pending[physical]
            };
            if !full_overwrite || !pending {
                self.materialize_active_row(row);
            }
            let can_overwrite = self.active_link.is_none()
                && (pending && full_overwrite || self.range_has_no_metadata(row, col, count));
            if can_overwrite {
                let mut template = TermCell::from_char(' ', self.fg, self.bg, self.attrs);
                let row_width = self.cols;
                let cells = self.active_row_mut(row);
                if cells.len() < row_width {
                    cells.resize(row_width, template);
                }
                for (destination, byte) in cells[col..col + count]
                    .iter_mut()
                    .zip(bytes[offset..offset + count].iter().copied())
                {
                    template.scalar_or_cluster_id = u32::from(byte);
                    *destination = template;
                }
                if pending && full_overwrite {
                    if self.alternate_active {
                        self.alternate_blank_pending[physical] = false;
                        self.alternate_meta_count[physical] = 0;
                    } else {
                        self.primary_blank_pending[physical] = false;
                        self.primary_meta_count[physical] = 0;
                    }
                }
                self.mark_row(row);
            } else {
                for byte in bytes[offset..offset + count].iter().copied() {
                    self.write_char(char::from(byte));
                }
                offset += count;
                continue;
            }
            offset += count;
            if offset < bytes.len() {
                if let Some(wrapped) = self.wrap_flags_mut().get_mut(row) {
                    *wrapped = true;
                }
                self.cursor_mut().col = 0;
                self.line_feed_inner();
            } else if count == available {
                self.cursor_mut().col = self.cols - 1;
                self.cursor_mut().wrap_pending = true;
            } else {
                self.cursor_mut().col = col + count;
                self.cursor_mut().wrap_pending = false;
            }
        }
    }

    pub(super) fn write_char(&mut self, value: char) {
        if self.should_extend_previous(value) {
            self.append_combining(value);
            return;
        }
        if self.cursor().wrap_pending {
            let row = self.cursor().row;
            if let Some(wrapped) = self.wrap_flags_mut().get_mut(row) {
                *wrapped = true;
            }
            self.cursor_mut().col = 0;
            self.line_feed_inner();
        }
        let width = char_width(value).max(1).min(self.cols);
        if width == 2 && self.cursor().col + 1 >= self.cols {
            let row = self.cursor().row;
            if let Some(wrapped) = self.wrap_flags_mut().get_mut(row) {
                *wrapped = true;
            }
            self.cursor_mut().col = 0;
            self.line_feed_inner();
        }
        let row = self.cursor().row;
        let col = self.cursor().col.min(self.cols - 1);
        self.erase_cell(row, col);
        let mut lead = TermCell::from_char(value, self.fg, self.bg, self.attrs);
        if width == 2 {
            lead.attr_flags |= TERM_ATTR_WIDE_LEAD;
        }
        if let Some(link) = self.active_link {
            lead.hyperlink_or_cluster_tag = (link + 1) as u16;
            self.retain_cell(lead);
        }
        self.replace_active_cell(row, col, lead);
        if width == 2 && col + 1 < self.cols {
            self.erase_cell(row, col + 1);
            let mut spacer =
                TermCell::from_char(' ', self.fg, self.bg, self.attrs | TERM_ATTR_WIDE_SPACER);
            spacer.hyperlink_or_cluster_tag = lead.hyperlink_or_cluster_tag;
            if spacer.hyperlink_or_cluster_tag != 0 {
                self.retain_cell(spacer);
            }
            self.replace_active_cell(row, col + 1, spacer);
        }
        self.mark_row(row);
        let next = col + width;
        if next >= self.cols {
            self.cursor_mut().col = self.cols - 1;
            self.cursor_mut().wrap_pending = true;
        } else {
            self.cursor_mut().col = next;
            self.cursor_mut().wrap_pending = false;
        }
    }

    fn should_extend_previous(&self, value: char) -> bool {
        if is_grapheme_extend(value) {
            return true;
        }
        let cursor = *self.cursor();
        let (row, mut col) = if cursor.wrap_pending {
            (cursor.row, cursor.col)
        } else if cursor.col > 0 {
            (cursor.row, cursor.col - 1)
        } else if cursor.row > 0 {
            (cursor.row - 1, self.cols - 1)
        } else {
            return false;
        };
        let Some(previous) = self.active_row(row).get(col).copied() else {
            return false;
        };
        if previous.attr_flags & TERM_ATTR_WIDE_SPACER != 0 && col > 0 {
            col -= 1;
        }
        let previous = &self.active_row(row)[col];
        if let Some(text) = self.grapheme_text(previous) {
            if is_regional_indicator(value) {
                return text
                    .chars()
                    .rev()
                    .take_while(|ch| is_regional_indicator(*ch))
                    .count()
                    % 2
                    == 1;
            }
            return text.ends_with('\u{200d}');
        }
        let Some(previous) = char::from_u32(previous.scalar_or_cluster_id) else {
            return false;
        };
        if is_regional_indicator(value) {
            is_regional_indicator(previous)
        } else {
            previous == '\u{200d}'
        }
    }

    fn append_combining(&mut self, value: char) {
        let cursor = *self.cursor();
        let mut col = if cursor.wrap_pending {
            cursor.col
        } else {
            cursor.col.saturating_sub(1)
        };
        let mut row = cursor.row;
        if !cursor.wrap_pending && cursor.col == 0 {
            if row == 0 {
                return;
            }
            row -= 1;
            col = self.cols - 1;
        }
        self.materialize_active_row(row);
        if self.active_row(row)[col].attr_flags & TERM_ATTR_WIDE_SPACER != 0 && col > 0 {
            col -= 1;
        }
        let old = self.active_row(row)[col];
        let mut text = if old.scalar_or_cluster_id & CLUSTER_MARK != 0 {
            let index = (old.scalar_or_cluster_id & !CLUSTER_MARK).saturating_sub(1) as usize;
            self.clusters
                .get(index)
                .and_then(Option::as_ref)
                .filter(|entry| entry.generation == old.hyperlink_or_cluster_tag)
                .map(|entry| entry.text.clone())
                .unwrap_or_default()
        } else {
            char::from_u32(old.scalar_or_cluster_id)
                .unwrap_or(' ')
                .to_string()
        };
        text.push(value);
        let fallback = text.chars().next().unwrap_or(' ');
        self.release_cell(old);
        let mut replacement = old;
        if let Some((id, generation)) = self.alloc_cluster(text) {
            replacement.scalar_or_cluster_id = id;
            replacement.hyperlink_or_cluster_tag = generation;
        } else {
            replacement.scalar_or_cluster_id = u32::from(fallback);
            replacement.hyperlink_or_cluster_tag = 0;
        }
        self.store_active_cell_without_release(row, col, old, replacement);
        self.mark_row(row);
    }

    pub(super) fn range_has_no_metadata(&mut self, row: usize, col: usize, count: usize) -> bool {
        if self.active_meta_count(row) == 0 {
            return true;
        }
        self.materialize_active_row(row);
        self.active_row(row)[col..col + count]
            .iter()
            .all(|cell| !cell_has_metadata(*cell))
    }
}

fn is_grapheme_extend(value: char) -> bool {
    matches!(value as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF |
        0xFE20..=0xFE2F | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF | 0x1F3FB..=0x1F3FF |
        0xE0020..=0xE007F
    ) || value == '\u{200d}'
}

fn is_regional_indicator(value: char) -> bool {
    matches!(value as u32, 0x1F1E6..=0x1F1FF)
}

fn char_width(value: char) -> usize {
    let code = value as u32;
    if is_grapheme_extend(value) {
        return 0;
    }
    if code <= 0x7F {
        return 1;
    }
    if matches!(code,
        0x1100..=0x115F | 0x2329..=0x232A | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 |
        0xF900..=0xFAFF | 0xFE10..=0xFE19 | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 |
        0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD
    ) {
        2
    } else {
        1
    }
}
