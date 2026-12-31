// @author kongweiguang

//! Logical wrapped-line reflow and row-owned viewport replacement on resize.

use super::TermGrid;
use crate::{TERM_ATTR_WIDE_LEAD, TERM_ATTR_WIDE_SPACER, TermCell};

impl TermGrid {
    pub(super) fn reflow_primary(&mut self, new_cols: usize, new_rows: usize) {
        let logical = self.collect_primary_logical_lines();
        let (rows, wraps) = wrap_logical_lines(logical, new_cols);
        self.install_reflowed_primary(rows, wraps, new_cols, new_rows);
    }

    pub(super) fn resize_alternate(&mut self, new_cols: usize, new_rows: usize) {
        let mut rows = blank_rows(new_rows, new_cols);
        let mut pending = vec![true; new_rows];
        let mut metadata = vec![0; new_rows];
        let mut wraps = vec![false; new_rows];
        for row in 0..self.rows.min(new_rows) {
            let physical = (self.alternate_head + row) % self.rows;
            self.materialize_alternate_physical(physical);
            let count = self.cols.min(new_cols);
            rows[row][..count].copy_from_slice(&self.alternate_rows[physical][..count]);
            pending[row] = false;
            metadata[row] = metadata_count(&rows[row]);
            wraps[row] = self.alternate_wrap[row];
        }
        self.alternate_rows = rows;
        self.alternate_blank_pending = pending;
        self.alternate_meta_count = metadata;
        self.alternate_wrap = wraps;
        self.alternate_head = 0;
        self.alternate_cursor.row = self.alternate_cursor.row.min(new_rows - 1);
        self.alternate_cursor.col = self.alternate_cursor.col.min(new_cols - 1);
        self.alternate_cursor.wrap_pending = false;
    }

    fn collect_primary_logical_lines(&mut self) -> Vec<Vec<TermCell>> {
        let mut logical = Vec::new();
        let mut current = Vec::new();
        for offset in 0..self.scrollback_len {
            let physical = (self.scrollback_head + offset) % self.max_scrollback;
            if self.scrollback_blank_pending[physical] {
                self.scrollback_rows[physical].fill(TermCell::BLANK);
                self.scrollback_blank_pending[physical] = false;
                self.scrollback_meta_count[physical] = 0;
            }
            append_logical_row(
                &self.scrollback_rows[physical],
                self.scrollback_wrap[physical],
                &mut current,
                &mut logical,
            );
        }
        for row in 0..self.rows {
            self.materialize_primary_row(row);
            let physical = (self.primary_head + row) % self.rows;
            append_logical_row(
                &self.primary_rows[physical],
                self.primary_wrap[row],
                &mut current,
                &mut logical,
            );
        }
        if !current.is_empty() {
            logical.push(current);
        }
        if logical.is_empty() {
            logical.push(Vec::new());
        }
        logical
    }

    fn install_reflowed_primary(
        &mut self,
        rows: Vec<Vec<TermCell>>,
        wraps: Vec<bool>,
        new_cols: usize,
        new_rows: usize,
    ) {
        let visible_start = rows.len().saturating_sub(new_rows);
        let history_end = visible_start;
        self.clear_scrollback();
        let row_bytes = new_cols.saturating_mul(size_of::<TermCell>());
        self.max_scrollback = self
            .scrollback_byte_limit
            .checked_div(row_bytes.max(1))
            .unwrap_or(0)
            .min(100_000)
            .min(self.max_scrollback);
        self.scrollback_rows = (0..self.max_scrollback).map(|_| Vec::new()).collect();
        self.scrollback_meta_count = vec![0; self.max_scrollback];
        self.scrollback_blank_pending = vec![true; self.max_scrollback];
        self.scrollback_wrap = vec![false; self.max_scrollback];
        self.scrollback_head = 0;
        self.scrollback_len = 0;
        let history_start = history_end.saturating_sub(self.max_scrollback);
        let mut retained = Vec::new();
        for source in (history_start..history_end).rev() {
            if !self.scrollback_budget.try_reserve(row_bytes) {
                break;
            }
            retained.push((rows[source].clone(), wraps[source]));
            self.scrollback_reserved_bytes += row_bytes;
        }
        retained.reverse();
        self.scrollback_len = retained.len();
        for (index, (row, wrapped)) in retained.into_iter().enumerate() {
            self.scrollback_rows[index] = row;
            self.scrollback_blank_pending[index] = false;
            self.scrollback_meta_count[index] = metadata_count(&self.scrollback_rows[index]);
            self.scrollback_wrap[index] = wrapped;
        }

        self.primary_rows = blank_rows(new_rows, new_cols);
        self.primary_meta_count = vec![0; new_rows];
        self.primary_blank_pending = vec![true; new_rows];
        self.primary_wrap = vec![false; new_rows];
        self.primary_head = 0;
        let visible_count = rows.len().saturating_sub(visible_start).min(new_rows);
        let destination_start = new_rows - visible_count;
        for index in 0..visible_count {
            let source = visible_start + index;
            let destination = destination_start + index;
            self.primary_rows[destination].copy_from_slice(&rows[source]);
            self.primary_blank_pending[destination] = false;
            self.primary_meta_count[destination] = metadata_count(&rows[source]);
            self.primary_wrap[destination] = wraps[source];
        }
        self.primary_cursor.row = self.primary_cursor.row.min(new_rows - 1);
        self.primary_cursor.col = self.primary_cursor.col.min(new_cols - 1);
        self.primary_cursor.wrap_pending = false;
        self.scrollback_unpushed = 0;
        self.scrollback_needs_snapshot = true;
    }
}

fn wrap_logical_lines(lines: Vec<Vec<TermCell>>, cols: usize) -> (Vec<Vec<TermCell>>, Vec<bool>) {
    let mut rows = Vec::new();
    let mut wraps = Vec::new();
    for line in lines {
        if line.is_empty() {
            rows.push(vec![TermCell::BLANK; cols]);
            wraps.push(false);
            continue;
        }
        let mut start = 0;
        while start < line.len() {
            let mut end = (start + cols).min(line.len());
            if end < line.len()
                && end > start
                && line[end - 1].attr_flags & TERM_ATTR_WIDE_LEAD != 0
                && line[end].attr_flags & TERM_ATTR_WIDE_SPACER != 0
            {
                end -= 1;
            }
            if end == start {
                end = (start + 2).min(line.len());
            }
            let mut row = vec![TermCell::BLANK; cols];
            let count = (end - start).min(cols);
            if cols == 1 && end - start > 1 {
                let mut cell = line[start];
                cell.attr_flags &= !(TERM_ATTR_WIDE_LEAD | TERM_ATTR_WIDE_SPACER);
                row[0] = cell;
            } else if count > 0 {
                row[..count].copy_from_slice(&line[start..start + count]);
            }
            rows.push(row);
            wraps.push(end < line.len());
            start = end;
        }
    }
    (rows, wraps)
}

fn append_logical_row(
    row: &[TermCell],
    wrapped: bool,
    current: &mut Vec<TermCell>,
    output: &mut Vec<Vec<TermCell>>,
) {
    let used = if wrapped {
        row.len()
    } else {
        row.iter()
            .rposition(|cell| !is_padding(*cell))
            .map_or(0, |index| index + 1)
    };
    current.extend_from_slice(&row[..used]);
    if !wrapped {
        output.push(core::mem::take(current));
    }
}

fn metadata_count(row: &[TermCell]) -> u32 {
    u32::try_from(
        row.iter()
            .filter(|cell| super::screen::cell_has_metadata(**cell))
            .count(),
    )
    .unwrap_or(u32::MAX)
}

fn blank_rows(rows: usize, cols: usize) -> Vec<Vec<TermCell>> {
    (0..rows).map(|_| vec![TermCell::BLANK; cols]).collect()
}

impl Drop for TermGrid {
    fn drop(&mut self) {
        self.scrollback_budget
            .release(self.scrollback_reserved_bytes);
        self.scrollback_reserved_bytes = 0;
    }
}

fn is_padding(cell: TermCell) -> bool {
    cell.scalar_or_cluster_id == u32::from(b' ')
        && cell.hyperlink_or_cluster_tag == 0
        && cell.attr_flags & (TERM_ATTR_WIDE_LEAD | TERM_ATTR_WIDE_SPACER) == 0
}
