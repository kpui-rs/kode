// @author kongweiguang

//! VT operation adapter, ANSI rendition colors, and grid clearing behavior.

use std::sync::OnceLock;
use std::time::Instant;

use super::{MAX_OSC_133_PER_DELTA, TermGrid, screen::AlternateTransition};
use crate::vt_parser::{Osc133Event, VtSink};
use crate::{
    Osc133Record, TERM_ATTR_BOLD, TERM_ATTR_INVERSE, TERM_ATTR_ITALIC, TERM_ATTR_UNDERLINE,
    TermCell,
};

/// Returns monotonic elapsed milliseconds for `OSC 133` command duration tracking.
fn monotonic_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let origin = EPOCH.get_or_init(Instant::now);
    u64::try_from(origin.elapsed().as_millis()).unwrap_or(u64::MAX)
}

impl VtSink for TermGrid {
    fn print_ascii(&mut self, bytes: &[u8]) {
        self.print_ascii_run(bytes);
    }

    fn print_char(&mut self, value: char) {
        self.write_char(value);
    }

    fn line_feed(&mut self) {
        self.line_feed_inner();
    }

    fn horizontal_tab(&mut self) {
        let next = ((self.cursor().col / 8) + 1) * 8;
        self.cursor_mut().col = next.min(self.cols - 1);
        self.cursor_mut().wrap_pending = false;
    }

    fn move_cursor(&mut self, row_delta: i32, col_delta: i32) {
        let max_row = self.rows.saturating_sub(1) as i32;
        let max_col = self.cols.saturating_sub(1) as i32;
        let cursor = self.cursor_mut();
        cursor.row = (cursor.row as i32 + row_delta).clamp(0, max_row) as usize;
        cursor.col = (cursor.col as i32 + col_delta).clamp(0, max_col) as usize;
        cursor.wrap_pending = false;
    }

    fn set_cursor(&mut self, row: u16, col: u16) {
        let max_row = self.rows - 1;
        let max_col = self.cols - 1;
        let cursor = self.cursor_mut();
        if row > 0 {
            cursor.row = usize::from(row.saturating_sub(1)).min(max_row);
        }
        if col > 0 {
            cursor.col = usize::from(col.saturating_sub(1)).min(max_col);
        }
        cursor.wrap_pending = false;
    }

    fn erase_display(&mut self, mode: u16) {
        let cursor = *self.cursor();
        match mode {
            0 => {
                for row in cursor.row..self.rows {
                    let first = if row == cursor.row { cursor.col } else { 0 };
                    for col in first..self.cols {
                        self.erase_cell(row, col);
                    }
                }
                self.mark_rows(cursor.row, self.rows - 1);
            }
            1 => {
                for row in 0..=cursor.row {
                    let end = if row == cursor.row {
                        cursor.col + 1
                    } else {
                        self.cols
                    };
                    for col in 0..end {
                        self.erase_cell(row, col);
                    }
                }
                self.mark_rows(0, cursor.row);
            }
            2 | 3 => {
                for row in 0..self.rows {
                    for col in 0..self.cols {
                        self.erase_cell(row, col);
                    }
                }
                if mode == 3 {
                    self.clear_scrollback();
                }
                self.request_full_repaint();
            }
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: u16) {
        let cursor = *self.cursor();
        let (first, end) = match mode {
            0 => (cursor.col, self.cols),
            1 => (0, cursor.col + 1),
            2 => (0, self.cols),
            _ => return,
        };
        for col in first..end {
            self.erase_cell(cursor.row, col);
        }
        self.mark_row(cursor.row);
    }

    fn insert_lines(&mut self, count: u16) {
        let row = self.cursor().row;
        if row <= self.scroll_bottom {
            self.scroll_down_region(count, row, self.scroll_bottom);
        }
    }

    fn delete_lines(&mut self, count: u16) {
        let row = self.cursor().row;
        if row <= self.scroll_bottom {
            self.scroll_up_region(count, row, self.scroll_bottom, false);
        }
    }

    fn delete_chars(&mut self, count: u16) {
        let cursor = *self.cursor();
        let amount = usize::from(count).min(self.cols - cursor.col);
        self.materialize_active_row(cursor.row);
        for col in cursor.col..cursor.col + amount {
            self.erase_cell(cursor.row, col);
        }
        let cols = self.cols;
        let cells = self.active_row_mut(cursor.row);
        cells.copy_within(cursor.col + amount..cols, cursor.col);
        cells[cols - amount..].fill(TermCell::BLANK);
        self.recount_active_row(cursor.row);
        self.mark_row(cursor.row);
    }

    fn insert_chars(&mut self, count: u16) {
        let cursor = *self.cursor();
        let amount = usize::from(count).min(self.cols - cursor.col);
        self.materialize_active_row(cursor.row);
        for col in self.cols - amount..self.cols {
            self.erase_cell(cursor.row, col);
        }
        let cols = self.cols;
        let cells = self.active_row_mut(cursor.row);
        cells.copy_within(cursor.col..cols - amount, cursor.col + amount);
        cells[cursor.col..cursor.col + amount].fill(TermCell::BLANK);
        self.recount_active_row(cursor.row);
        self.mark_row(cursor.row);
    }

    fn erase_chars(&mut self, count: u16) {
        let cursor = *self.cursor();
        let amount = usize::from(count).min(self.cols - cursor.col);
        for col in cursor.col..cursor.col + amount {
            self.erase_cell(cursor.row, col);
        }
        self.mark_row(cursor.row);
    }

    fn set_scroll_region(&mut self, top: u16, bottom: u16) {
        let max_row = self.rows - 1;
        let top = usize::from(top.saturating_sub(1)).min(max_row);
        let bottom = if bottom == u16::MAX {
            max_row
        } else {
            usize::from(bottom.saturating_sub(1)).min(max_row)
        };
        if top < bottom {
            self.scroll_top = top;
            self.scroll_bottom = bottom;
            self.cursor_mut().row = top;
            self.cursor_mut().col = 0;
        }
    }

    fn scroll(&mut self, count: u16, down: bool) {
        if down {
            self.scroll_down_region(count, self.scroll_top, self.scroll_bottom);
        } else {
            self.scroll_up_region(
                count,
                self.scroll_top,
                self.scroll_bottom,
                self.scroll_top == 0,
            );
        }
    }

    fn set_sgr(&mut self, params: &[u16]) {
        let mut index = 0;
        while index < params.len() {
            match params[index] {
                0 => {
                    self.fg = super::DEFAULT_FG;
                    self.bg = 0;
                    self.attrs = 0;
                }
                1 => self.attrs |= TERM_ATTR_BOLD,
                3 => self.attrs |= TERM_ATTR_ITALIC,
                4 => self.attrs |= TERM_ATTR_UNDERLINE,
                7 => self.attrs |= TERM_ATTR_INVERSE,
                22 => self.attrs &= !TERM_ATTR_BOLD,
                23 => self.attrs &= !TERM_ATTR_ITALIC,
                24 => self.attrs &= !TERM_ATTR_UNDERLINE,
                27 => self.attrs &= !TERM_ATTR_INVERSE,
                30..=37 => self.fg = ansi_color((params[index] - 30) as u8, false),
                40..=47 => self.bg = ansi_color((params[index] - 40) as u8, false),
                90..=97 => self.fg = ansi_color((params[index] - 90) as u8, true),
                100..=107 => self.bg = ansi_color((params[index] - 100) as u8, true),
                39 => self.fg = super::DEFAULT_FG,
                49 => self.bg = 0,
                38 | 48 if index + 2 < params.len() && params[index + 1] == 5 => {
                    let color = xterm_color(params[index + 2]);
                    if params[index] == 38 {
                        self.fg = color;
                    } else {
                        self.bg = color;
                    }
                    index += 2;
                }
                38 | 48 if index + 4 < params.len() && params[index + 1] == 2 => {
                    let color = rgba(params[index + 2], params[index + 3], params[index + 4]);
                    if params[index] == 38 {
                        self.fg = color;
                    } else {
                        self.bg = color;
                    }
                    index += 4;
                }
                _ => {}
            }
            index += 1;
        }
    }

    fn set_private_mode(&mut self, mode: u16, enabled: bool) {
        match (mode, enabled) {
            (47, true) => self.switch_alternate(AlternateTransition::Enter),
            (47, false) => self.switch_alternate(AlternateTransition::Leave),
            (1049, true) => self.switch_alternate(AlternateTransition::EnterAndSave),
            (1049, false) => self.switch_alternate(AlternateTransition::LeaveAndRestore),
            (25, enabled) => self.cursor_visible = enabled,
            (2004, enabled) if self.bracketed_paste != enabled => {
                self.bracketed_paste = enabled;
                self.meta_dirty = true;
            }
            (2026, enabled) => self.sync_output = enabled,
            _ => {}
        }
    }

    fn set_title(&mut self, title: &str) {
        self.title.clear();
        self.title.extend(title.chars().take(256));
    }

    fn set_hyperlink(&mut self, uri: Option<&str>) {
        self.set_hyperlink(uri);
    }

    fn osc_133(&mut self, event: Osc133Event) {
        if self.pending_osc_133.len() >= MAX_OSC_133_PER_DELTA {
            self.pending_osc_133.remove(0);
        }
        let screen_row = u16::try_from(self.cursor().row).unwrap_or(0);
        self.pending_osc_133.push(Osc133Record {
            event,
            screen_row,
            timestamp_ms: monotonic_ms(),
        });
        self.meta_dirty = true;
    }

    fn reset(&mut self) {
        self.erase_display(2);
        self.switch_alternate(AlternateTransition::LeaveAndRestore);
        self.primary_cursor = super::CursorState::default();
        self.alternate_cursor = super::CursorState::default();
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.fg = super::DEFAULT_FG;
        self.bg = 0;
        self.attrs = 0;
        self.active_link = None;
        self.pending_osc_133.clear();
        self.bracketed_paste = false;
        self.sync_output = false;
        self.set_hyperlink(None);
        self.clear_scrollback();
        self.request_full_repaint();
    }
}

impl TermGrid {
    pub(super) fn mark_rows(&mut self, top: usize, bottom: usize) {
        for row in top..=bottom.min(self.rows - 1) {
            self.mark_row(row);
        }
        if bottom.saturating_sub(top) > self.rows / 2 {
            self.full_repaint = true;
        }
    }
}

fn ansi_color(index: u8, bright: bool) -> u32 {
    const NORMAL: [u32; 8] = [
        0x000000FF, 0xCD3131FF, 0x0DBC79FF, 0xE5E510FF, 0x2472C8FF, 0xBC3FBCFF, 0x11A8CDFF,
        0xE5E5E5FF,
    ];
    const BRIGHT: [u32; 8] = [
        0x666666FF, 0xF14C4CFF, 0x23D18BFF, 0xF5F543FF, 0x3B8EEAFF, 0xD670D6FF, 0x29B8DBFF,
        0xFFFFFFFF,
    ];
    if bright {
        BRIGHT[usize::from(index.min(7))]
    } else {
        NORMAL[usize::from(index.min(7))]
    }
}

fn xterm_color(index: u16) -> u32 {
    let index = index.min(255);
    match index {
        0..=7 => ansi_color(index as u8, false),
        8..=15 => ansi_color((index - 8) as u8, true),
        16..=231 => {
            let offset = index - 16;
            let levels = [0, 95, 135, 175, 215, 255];
            rgba(
                levels[usize::from(offset / 36)],
                levels[usize::from((offset / 6) % 6)],
                levels[usize::from(offset % 6)],
            )
        }
        _ => {
            let level = 8 + u32::from(index - 232) * 10;
            (level << 24) | (level << 16) | (level << 8) | 0xFF
        }
    }
}

fn rgba(red: u16, green: u16, blue: u16) -> u32 {
    (u32::from(red.min(255)) << 24)
        | (u32::from(green.min(255)) << 16)
        | (u32::from(blue.min(255)) << 8)
        | 0xFF
}
