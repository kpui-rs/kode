// @author kongweiguang

//! O(1) full-screen row swaps, partial-region row rotations, and bounded scrollback eviction.

use super::TermGrid;
use crate::TermCell;
use crate::grid::screen::cell_has_reference;

impl TermGrid {
    pub(super) fn line_feed_inner(&mut self) {
        let row = self.cursor().row;
        if row >= self.scroll_bottom {
            let top = self.scroll_top;
            let bottom = self.scroll_bottom;
            self.scroll_up_region(1, top, bottom, top == 0);
        } else {
            self.cursor_mut().row = (row + 1).min(self.rows - 1);
        }
        self.cursor_mut().wrap_pending = false;
    }

    pub(super) fn scroll_up_region(
        &mut self,
        count: u16,
        top: usize,
        bottom: usize,
        save_history: bool,
    ) {
        let amount = usize::from(count).min(bottom.saturating_sub(top) + 1);
        let full_screen = top == 0 && bottom + 1 == self.rows;
        for _ in 0..amount {
            if full_screen {
                self.scroll_up_full(save_history);
            } else {
                self.scroll_up_partial(top, bottom);
            }
            self.mark_region(top, bottom);
        }
    }

    pub(super) fn scroll_down_region(&mut self, count: u16, top: usize, bottom: usize) {
        let amount = usize::from(count).min(bottom.saturating_sub(top) + 1);
        let full_screen = top == 0 && bottom + 1 == self.rows;
        for _ in 0..amount {
            if full_screen {
                self.scroll_down_full();
            } else {
                self.scroll_down_partial(top, bottom);
            }
            self.mark_region(top, bottom);
        }
    }

    pub(super) fn clear_scrollback(&mut self) {
        for slot in 0..self.max_scrollback {
            self.release_scrollback_row(slot);
            self.scrollback_rows[slot] = Vec::new();
            self.scrollback_blank_pending[slot] = true;
            self.scrollback_wrap[slot] = false;
        }
        self.scrollback_budget
            .release(self.scrollback_reserved_bytes);
        self.scrollback_reserved_bytes = 0;
        self.scrollback_head = 0;
        self.scrollback_len = 0;
        self.scrollback_unpushed = 0;
        self.scrollback_needs_snapshot = true;
    }

    fn scroll_up_full(&mut self, save_history: bool) {
        let physical = if self.alternate_active {
            self.alternate_head
        } else {
            self.primary_head
        };
        let wrapped = if self.alternate_active {
            self.alternate_wrap.first().copied().unwrap_or(false)
        } else {
            self.primary_wrap.first().copied().unwrap_or(false)
        };
        if self.alternate_active {
            self.release_alternate_row(physical);
            self.alternate_meta_count[physical] = 0;
            self.alternate_blank_pending[physical] = true;
            self.alternate_head = (physical + 1) % self.rows;
            shift_up(&mut self.alternate_wrap);
            return;
        }

        if save_history && self.max_scrollback > 0 {
            let row_bytes = self.cols.saturating_mul(size_of::<TermCell>());
            let can_add = self.scrollback_len < self.max_scrollback
                && self.scrollback_reserved_bytes.saturating_add(row_bytes)
                    <= self.scrollback_byte_limit
                && self.scrollback_budget.try_reserve(row_bytes);
            let slot = if can_add {
                self.scrollback_reserved_bytes += row_bytes;
                let slot = (self.scrollback_head + self.scrollback_len) % self.max_scrollback;
                self.scrollback_len += 1;
                self.scrollback_unpushed = self.scrollback_unpushed.saturating_add(1);
                slot
            } else if self.scrollback_len > 0 {
                let slot = self.scrollback_head;
                self.release_scrollback_row(slot);
                self.scrollback_head = (self.scrollback_head + 1) % self.max_scrollback;
                self.scrollback_needs_snapshot = true;
                slot
            } else {
                self.release_primary_row(physical);
                self.primary_rows[physical].fill(TermCell::BLANK);
                self.primary_blank_pending[physical] = false;
                self.primary_meta_count[physical] = 0;
                self.primary_head = (physical + 1) % self.rows;
                shift_up(&mut self.primary_wrap);
                return;
            };
            core::mem::swap(
                &mut self.primary_rows[physical],
                &mut self.scrollback_rows[slot],
            );
            core::mem::swap(
                &mut self.primary_meta_count[physical],
                &mut self.scrollback_meta_count[slot],
            );
            core::mem::swap(
                &mut self.primary_blank_pending[physical],
                &mut self.scrollback_blank_pending[slot],
            );
            self.scrollback_wrap[slot] = wrapped;
        } else {
            self.release_primary_row(physical);
        }
        self.primary_blank_pending[physical] = true;
        self.primary_meta_count[physical] = 0;
        self.primary_head = (physical + 1) % self.rows;
        shift_up(&mut self.primary_wrap);
    }

    fn scroll_down_full(&mut self) {
        let physical = if self.alternate_active {
            (self.alternate_head + self.rows - 1) % self.rows
        } else {
            (self.primary_head + self.rows - 1) % self.rows
        };
        if self.alternate_active {
            self.release_alternate_row(physical);
            self.alternate_blank_pending[physical] = true;
            self.alternate_meta_count[physical] = 0;
            self.alternate_head = physical;
            shift_down(&mut self.alternate_wrap);
        } else {
            self.release_primary_row(physical);
            self.primary_blank_pending[physical] = true;
            self.primary_meta_count[physical] = 0;
            self.primary_head = physical;
            shift_down(&mut self.primary_wrap);
        }
    }

    fn scroll_up_partial(&mut self, top: usize, bottom: usize) {
        let dropped = self.row_index(top);
        self.release_active_physical_row(dropped);
        for row in top..bottom {
            let destination = self.row_index(row);
            let source = self.row_index(row + 1);
            self.swap_active_rows(destination, source);
        }
        let blank = self.row_index(bottom);
        self.set_active_row_blank(blank);
        self.wrap_flags_mut().copy_within(top + 1..=bottom, top);
        if let Some(last) = self.wrap_flags_mut().get_mut(bottom) {
            *last = false;
        }
    }

    fn scroll_down_partial(&mut self, top: usize, bottom: usize) {
        let dropped = self.row_index(bottom);
        self.release_active_physical_row(dropped);
        for row in (top + 1..=bottom).rev() {
            let destination = self.row_index(row);
            let source = self.row_index(row - 1);
            self.swap_active_rows(destination, source);
        }
        let blank = self.row_index(top);
        self.set_active_row_blank(blank);
        self.wrap_flags_mut().copy_within(top..bottom, top + 1);
        self.wrap_flags_mut()[top] = false;
    }

    fn swap_active_rows(&mut self, first: usize, second: usize) {
        if self.alternate_active {
            self.alternate_rows.swap(first, second);
            self.alternate_meta_count.swap(first, second);
            self.alternate_blank_pending.swap(first, second);
        } else {
            self.primary_rows.swap(first, second);
            self.primary_meta_count.swap(first, second);
            self.primary_blank_pending.swap(first, second);
        }
    }

    fn set_active_row_blank(&mut self, physical: usize) {
        if self.alternate_active {
            self.alternate_meta_count[physical] = 0;
            self.alternate_blank_pending[physical] = true;
        } else {
            self.primary_meta_count[physical] = 0;
            self.primary_blank_pending[physical] = true;
        }
    }

    fn release_active_physical_row(&mut self, physical: usize) {
        if self.alternate_active {
            self.release_alternate_row(physical);
            self.alternate_meta_count[physical] = 0;
        } else {
            self.release_primary_row(physical);
            self.primary_meta_count[physical] = 0;
        }
    }

    fn release_primary_row(&mut self, physical: usize) {
        if self.primary_meta_count[physical] == 0 || self.primary_blank_pending[physical] {
            return;
        }
        for col in 0..self.cols {
            let cell = self.primary_rows[physical][col];
            if cell_has_reference(cell) {
                self.release_cell(cell);
            }
        }
    }

    fn release_alternate_row(&mut self, physical: usize) {
        if self.alternate_meta_count[physical] == 0 || self.alternate_blank_pending[physical] {
            return;
        }
        for col in 0..self.cols {
            let cell = self.alternate_rows[physical][col];
            if cell_has_reference(cell) {
                self.release_cell(cell);
            }
        }
    }

    fn release_scrollback_row(&mut self, physical: usize) {
        if self.scrollback_meta_count[physical] == 0 || self.scrollback_blank_pending[physical] {
            self.scrollback_meta_count[physical] = 0;
            return;
        }
        for col in 0..self.cols {
            let cell = self.scrollback_rows[physical][col];
            if cell_has_reference(cell) {
                self.release_cell(cell);
            }
        }
        self.scrollback_meta_count[physical] = 0;
    }

    fn mark_region(&mut self, top: usize, bottom: usize) {
        if bottom.saturating_sub(top) > self.rows / 2 {
            self.full_repaint = true;
            return;
        }
        for row in top..=bottom.min(self.rows - 1) {
            self.mark_row(row);
        }
    }
}

fn shift_up(rows: &mut [bool]) {
    if rows.len() > 1 {
        rows.copy_within(1.., 0);
    }
    if let Some(last) = rows.last_mut() {
        *last = false;
    }
}

fn shift_down(rows: &mut [bool]) {
    if rows.len() > 1 {
        rows.copy_within(..rows.len() - 1, 1);
    }
    if let Some(first) = rows.first_mut() {
        *first = false;
    }
}
