// @author kongweiguang
#![deny(unsafe_code)]

//! Scrollback row payload helpers for `GridDelta` so UI mirrors never lose burst-scrolled lines.

use crate::{GridDelta, TermCell};

/// Maximum historical scrollback rows packed into a single `GridDelta` snapshot.
pub const MAX_DELTA_SCROLLBACK_ROWS: usize = 200;

impl GridDelta {
    /// Records the logical scrollback index (`0` = oldest retained row) of slot `0` in this delta.
    #[must_use]
    pub const fn with_scrollback_start(mut self, start: u32) -> Self {
        self.scrollback_start = start;
        self
    }

    /// Marks whether the attached scrollback rows replace the entire mirror scrollback prefix.
    #[must_use]
    pub const fn with_scrollback_snapshot(mut self, snapshot: bool) -> Self {
        self.scrollback_snapshot = snapshot;
        self
    }

    /// Appends one scrollback row snapshot matching `meta.cols()`.
    ///
    /// Returns `false` if `row_cells.len() != meta.cols()` or the delta exceeds
    /// [`MAX_DELTA_SCROLLBACK_ROWS`].
    pub fn push_scrollback_row(&mut self, row_cells: &[TermCell]) -> bool {
        let expected_cols = usize::from(self.meta.cols());
        let current_rows = self.scrollback_row_count();
        if row_cells.len() != expected_cols || current_rows >= MAX_DELTA_SCROLLBACK_ROWS {
            return false;
        }
        self.scrollback_cells.extend_from_slice(row_cells);
        true
    }

    /// Returns the logical scrollback index of the first packed scrollback row.
    #[must_use]
    pub const fn scrollback_start(&self) -> u32 {
        self.scrollback_start
    }

    /// Returns `true` when the scrollback payload replaces the mirror's retained prefix.
    #[must_use]
    pub const fn is_scrollback_snapshot(&self) -> bool {
        self.scrollback_snapshot
    }

    /// Returns the number of scrollback rows packed in this delta.
    #[must_use]
    pub fn scrollback_row_count(&self) -> usize {
        let stride = usize::from(self.meta.cols()).max(1);
        self.scrollback_cells.len() / stride
    }

    /// Returns the `meta.cols()` cells for one packed scrollback row slot.
    #[must_use]
    pub fn scrollback_row_cells(&self, slot: usize) -> Option<&[TermCell]> {
        let stride = usize::from(self.meta.cols());
        let start = slot.checked_mul(stride)?;
        let end = start.checked_add(stride)?;
        self.scrollback_cells.get(start..end)
    }
}
