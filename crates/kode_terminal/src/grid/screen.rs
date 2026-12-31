// @author kongweiguang

//! Cell metadata lifetimes, lazy row initialization, and alternate-screen transitions.

use super::{
    CLUSTER_MARK, CLUSTER_TEXT_LIMIT, ClusterEntry, CursorState, HyperlinkEntry,
    SavedTerminalState, TermGrid,
};
use crate::{TERM_ATTR_WIDE_LEAD, TERM_ATTR_WIDE_SPACER, TermCell};

/// Cursor and screen state transition requested by DEC alternate-screen modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AlternateTransition {
    /// Enters the alternate screen without saving the primary cursor.
    Enter,
    /// Saves primary cursor and rendition before entering the alternate screen.
    EnterAndSave,
    /// Returns to the primary screen without restoring saved state.
    Leave,
    /// Returns to the primary screen and restores the state saved by mode 1049.
    LeaveAndRestore,
}

impl TermGrid {
    /// Returns `true` when DEC private mode 2026 synchronized output is active.
    #[must_use]
    pub const fn is_sync_output(&self) -> bool {
        self.sync_output
    }

    pub(super) fn release_cell(&mut self, cell: TermCell) {
        if cell.scalar_or_cluster_id & CLUSTER_MARK != 0 {
            let index = (cell.scalar_or_cluster_id & !CLUSTER_MARK).saturating_sub(1) as usize;
            if let Some(Some(entry)) = self.clusters.get_mut(index)
                && entry.generation == cell.hyperlink_or_cluster_tag
            {
                entry.refs = entry.refs.saturating_sub(1);
                if entry.refs == 0 {
                    self.clusters[index] = None;
                    self.cluster_free.push(index);
                }
            }
        } else if cell.hyperlink_or_cluster_tag != 0 {
            let index = usize::from(cell.hyperlink_or_cluster_tag - 1);
            if let Some(Some(entry)) = self.hyperlinks.get_mut(index) {
                entry.refs = entry.refs.saturating_sub(1);
                if entry.refs == 0 && self.active_link != Some(index) {
                    self.hyperlinks[index] = None;
                    self.hyperlink_free.push(index);
                }
            }
        }
    }

    pub(super) fn retain_cell(&mut self, cell: TermCell) {
        if cell.scalar_or_cluster_id & CLUSTER_MARK != 0 {
            let index = (cell.scalar_or_cluster_id & !CLUSTER_MARK).saturating_sub(1) as usize;
            if let Some(Some(entry)) = self.clusters.get_mut(index)
                && entry.generation == cell.hyperlink_or_cluster_tag
            {
                entry.refs = entry.refs.saturating_add(1);
            }
        } else if cell.hyperlink_or_cluster_tag != 0 {
            let index = usize::from(cell.hyperlink_or_cluster_tag - 1);
            if let Some(Some(entry)) = self.hyperlinks.get_mut(index) {
                entry.refs = entry.refs.saturating_add(1);
            }
        }
    }

    pub(super) fn alloc_cluster(&mut self, text: String) -> Option<(u32, u16)> {
        if text.len() > CLUSTER_TEXT_LIMIT || self.cluster_limit == 0 {
            return None;
        }
        let index = if let Some(index) = self.cluster_free.pop() {
            index
        } else if self.clusters.len() < self.cluster_limit {
            let index = self.clusters.len();
            self.clusters.push(None);
            self.cluster_generations.push(0);
            index
        } else {
            return None;
        };
        let generation = self.cluster_generations[index].wrapping_add(1).max(1);
        self.cluster_generations[index] = generation;
        self.clusters[index] = Some(ClusterEntry {
            text,
            generation,
            refs: 1,
        });
        Some((CLUSTER_MARK | (index as u32 + 1), generation))
    }

    pub(super) fn alloc_link(&mut self, uri: &str) -> Option<usize> {
        if self.hyperlink_limit == 0 || uri.len() > 2048 {
            return None;
        }
        let index = if let Some(index) = self.hyperlink_free.pop() {
            index
        } else if self.hyperlinks.len() < self.hyperlink_limit {
            let index = self.hyperlinks.len();
            self.hyperlinks.push(None);
            index
        } else {
            return None;
        };
        self.hyperlinks[index] = Some(HyperlinkEntry {
            uri: uri.to_owned(),
            refs: 0,
        });
        Some(index)
    }

    pub(super) fn replace_active_cell(&mut self, row: usize, col: usize, cell: TermCell) {
        self.materialize_active_row(row);
        let physical = self.row_index(row);
        let old = self.active_row(row)[col];
        self.release_cell(old);
        self.store_active_cell(physical, col, old, cell);
    }

    pub(super) fn store_active_cell_without_release(
        &mut self,
        row: usize,
        col: usize,
        old: TermCell,
        cell: TermCell,
    ) {
        let physical = self.row_index(row);
        self.store_active_cell(physical, col, old, cell);
    }

    pub(super) fn recount_active_row(&mut self, logical_row: usize) {
        self.materialize_active_row(logical_row);
        let physical = self.row_index(logical_row);
        let count = if self.alternate_active {
            self.alternate_rows[physical]
                .iter()
                .filter(|cell| cell_has_metadata(**cell))
                .count()
        } else {
            self.primary_rows[physical]
                .iter()
                .filter(|cell| cell_has_metadata(**cell))
                .count()
        };
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        if self.alternate_active {
            self.alternate_meta_count[physical] = count;
        } else {
            self.primary_meta_count[physical] = count;
        }
    }

    fn store_active_cell(
        &mut self,
        physical_row: usize,
        col: usize,
        old: TermCell,
        cell: TermCell,
    ) {
        let old_meta = cell_has_metadata(old);
        let new_meta = cell_has_metadata(cell);
        if old_meta != new_meta {
            if self.alternate_active {
                let count = &mut self.alternate_meta_count[physical_row];
                if new_meta {
                    *count = count.saturating_add(1);
                } else {
                    *count = count.saturating_sub(1);
                }
            } else {
                let count = &mut self.primary_meta_count[physical_row];
                if new_meta {
                    *count = count.saturating_add(1);
                } else {
                    *count = count.saturating_sub(1);
                }
            }
        }
        let row = if self.alternate_active {
            &mut self.alternate_rows[physical_row]
        } else {
            &mut self.primary_rows[physical_row]
        };
        row[col] = cell;
    }

    pub(super) fn erase_cell(&mut self, row: usize, col: usize) {
        let blank = TermCell {
            fg_rgba: self.fg,
            bg_rgba: self.bg,
            attr_flags: self.attrs,
            ..TermCell::BLANK
        };
        self.replace_active_cell(row, col, blank);
    }

    pub(super) fn clear_physical_row(&mut self, physical_row: usize, alternate: bool) {
        let meta_count = if alternate {
            self.alternate_meta_count[physical_row]
        } else {
            self.primary_meta_count[physical_row]
        };
        if meta_count > 0 {
            for col in 0..self.cols {
                let cell = if alternate {
                    self.alternate_rows[physical_row][col]
                } else {
                    self.primary_rows[physical_row][col]
                };
                if cell_has_reference(cell) {
                    self.release_cell(cell);
                }
            }
        }
        if alternate {
            self.alternate_rows[physical_row].fill(TermCell::BLANK);
            self.alternate_meta_count[physical_row] = 0;
            self.alternate_blank_pending[physical_row] = false;
        } else {
            self.primary_rows[physical_row].fill(TermCell::BLANK);
            self.primary_meta_count[physical_row] = 0;
            self.primary_blank_pending[physical_row] = false;
        }
    }

    pub(super) fn materialize_primary_row(&mut self, logical_row: usize) {
        let physical = (self.primary_head + logical_row) % self.rows;
        if self.primary_blank_pending[physical] {
            self.primary_rows[physical].resize(self.cols, TermCell::BLANK);
            self.primary_rows[physical].fill(TermCell::BLANK);
            self.primary_blank_pending[physical] = false;
            self.primary_meta_count[physical] = 0;
        }
    }

    pub(super) fn materialize_alternate_physical(&mut self, physical_row: usize) {
        if self.alternate_blank_pending[physical_row] {
            self.alternate_rows[physical_row].fill(TermCell::BLANK);
            self.alternate_blank_pending[physical_row] = false;
            self.alternate_meta_count[physical_row] = 0;
        }
    }

    pub(super) fn set_hyperlink(&mut self, uri: Option<&str>) {
        let old = self.active_link.take();
        if let Some(index) = old
            && let Some(Some(entry)) = self.hyperlinks.get_mut(index)
            && entry.refs == 0
        {
            self.hyperlinks[index] = None;
            self.hyperlink_free.push(index);
        }
        self.active_link = uri.and_then(|uri| self.alloc_link(uri));
    }

    pub(super) fn switch_alternate(&mut self, transition: AlternateTransition) {
        let entering = matches!(
            transition,
            AlternateTransition::Enter | AlternateTransition::EnterAndSave
        );
        let save = matches!(transition, AlternateTransition::EnterAndSave);
        let restore = matches!(transition, AlternateTransition::LeaveAndRestore);
        if entering == self.alternate_active {
            return;
        }
        if entering {
            if save {
                self.saved_primary = Some(SavedTerminalState {
                    cursor: self.primary_cursor,
                    scroll_top: self.scroll_top,
                    scroll_bottom: self.scroll_bottom,
                    fg: self.fg,
                    bg: self.bg,
                    attrs: self.attrs,
                });
            }
            for physical in 0..self.rows {
                self.clear_physical_row(physical, true);
            }
            self.alternate_head = 0;
            self.alternate_wrap.fill(false);
            self.alternate_cursor = CursorState::default();
            self.alternate_active = true;
        } else {
            self.alternate_active = false;
            if restore && let Some(saved) = self.saved_primary.take() {
                self.primary_cursor = saved.cursor;
                self.scroll_top = saved.scroll_top;
                self.scroll_bottom = saved.scroll_bottom;
                self.fg = saved.fg;
                self.bg = saved.bg;
                self.attrs = saved.attrs;
            }
            self.scrollback_needs_snapshot = true;
        }
        self.request_full_repaint();
    }
}

pub(super) fn cell_has_reference(cell: TermCell) -> bool {
    cell.scalar_or_cluster_id & CLUSTER_MARK != 0 || cell.hyperlink_or_cluster_tag != 0
}

pub(super) fn cell_has_metadata(cell: TermCell) -> bool {
    cell_has_reference(cell) || cell.attr_flags & (TERM_ATTR_WIDE_LEAD | TERM_ATTR_WIDE_SPACER) != 0
}
