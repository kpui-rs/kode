// @author kongweiguang

//! Worker-owned terminal screens with row-owned storage and a bounded scrollback ring.

mod cells;
mod command_blocks;
mod metadata;
mod reflow;
mod screen;
mod scroll;
mod scrollback;
mod vt_ops;

#[cfg(test)]
mod tests;

pub use self::command_blocks::{
    CommandBlock, CommandBlockTracker, MIN_DURATION_BADGE_MS, MIN_FOLDABLE_OUTPUT_LINES,
};
pub use self::scrollback::{
    DEFAULT_CHUNK_ROWS, MAX_SCROLLBACK_LINES, MIN_SCROLLBACK_LINES, ScrollbackBudget,
    ScrollbackPolicy, global_scrollback_budget,
};
use crate::{
    GraphemeClusterSnapshot, GridDelta, Osc133Record, TermCell, TerminalRevision,
    TerminalSnapshotMeta,
};
use std::sync::Arc;

const CLUSTER_MARK: u32 = 0x8000_0000;
const DEFAULT_FG: u32 = 0xE6EA_F2FF;
const CLUSTER_TEXT_LIMIT: usize = 128;
const SESSION_SCROLLBACK_LIMIT: usize = 16 * 1024 * 1024;
pub(super) const MAX_OSC_133_PER_DELTA: usize = 256;

#[derive(Clone, Debug)]
struct ClusterEntry {
    text: String,
    generation: u16,
    refs: u32,
}

#[derive(Clone, Debug)]
struct HyperlinkEntry {
    uri: String,
    refs: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CursorState {
    col: usize,
    row: usize,
    wrap_pending: bool,
}

#[derive(Clone, Copy, Debug)]
struct SavedTerminalState {
    cursor: CursorState,
    scroll_top: usize,
    scroll_bottom: usize,
    fg: u32,
    bg: u32,
    attrs: u16,
}

/// Fixed-width terminal screens with worker-owned row vectors and epoch-retired text metadata.
#[derive(Debug)]
pub struct TermGrid {
    cols: usize,
    rows: usize,
    primary_rows: Vec<Vec<TermCell>>,
    primary_meta_count: Vec<u32>,
    primary_blank_pending: Vec<bool>,
    primary_head: usize,
    alternate_rows: Vec<Vec<TermCell>>,
    alternate_meta_count: Vec<u32>,
    alternate_blank_pending: Vec<bool>,
    alternate_head: usize,
    primary_wrap: Vec<bool>,
    alternate_wrap: Vec<bool>,
    primary_cursor: CursorState,
    alternate_cursor: CursorState,
    saved_primary: Option<SavedTerminalState>,
    alternate_active: bool,
    cursor_visible: bool,
    bracketed_paste: bool,
    sync_output: bool,
    meta_dirty: bool,
    scroll_top: usize,
    scroll_bottom: usize,
    scrollback_rows: Vec<Vec<TermCell>>,
    scrollback_meta_count: Vec<u32>,
    scrollback_blank_pending: Vec<bool>,
    scrollback_wrap: Vec<bool>,
    scrollback_head: usize,
    scrollback_len: usize,
    max_scrollback: usize,
    scrollback_byte_limit: usize,
    scrollback_reserved_bytes: usize,
    scrollback_budget: Arc<ScrollbackBudget>,
    dirty: Vec<bool>,
    full_repaint: bool,
    revision: TerminalRevision,
    fg: u32,
    bg: u32,
    attrs: u16,
    clusters: Vec<Option<ClusterEntry>>,
    cluster_generations: Vec<u16>,
    cluster_free: Vec<usize>,
    cluster_limit: usize,
    hyperlinks: Vec<Option<HyperlinkEntry>>,
    hyperlink_free: Vec<usize>,
    hyperlink_limit: usize,
    active_link: Option<usize>,
    pending_osc_133: Vec<Osc133Record>,
    title: String,
}

impl Default for TermGrid {
    fn default() -> Self {
        Self::new(80, 24)
    }
}

impl TermGrid {
    /// Creates a standard 80-by-24 terminal with ten thousand history rows.
    #[must_use]
    pub fn new(cols: u16, rows: u16) -> Self {
        Self::with_limits(cols, rows, 10_000, 16_384, 1024)
    }

    /// Creates a terminal with configurable bounded history and metadata tables.
    #[must_use]
    pub fn with_limits(
        cols: u16,
        rows: u16,
        max_scrollback: usize,
        cluster_limit: usize,
        hyperlink_limit: usize,
    ) -> Self {
        Self::with_limits_and_budget(
            cols,
            rows,
            max_scrollback,
            cluster_limit,
            hyperlink_limit,
            SESSION_SCROLLBACK_LIMIT,
            global_scrollback_budget(),
        )
    }

    /// Creates a grid with explicit per-session and shared lazy scrollback budgets.
    #[must_use]
    pub fn with_scrollback_budget(
        cols: u16,
        rows: u16,
        session_limit_bytes: usize,
        shared_budget: Arc<ScrollbackBudget>,
    ) -> Self {
        Self::with_limits_and_budget(
            cols,
            rows,
            usize::MAX,
            16_384,
            1024,
            session_limit_bytes.min(SESSION_SCROLLBACK_LIMIT),
            shared_budget,
        )
    }

    fn with_limits_and_budget(
        cols: u16,
        rows: u16,
        requested_scrollback: usize,
        cluster_limit: usize,
        hyperlink_limit: usize,
        scrollback_byte_limit: usize,
        scrollback_budget: Arc<ScrollbackBudget>,
    ) -> Self {
        let cols = usize::from(cols.max(1));
        let rows = usize::from(rows.max(1));
        let row_bytes = cols.saturating_mul(size_of::<TermCell>());
        let max_scrollback = requested_scrollback
            .min(100_000)
            .min(scrollback_byte_limit / row_bytes.max(1));
        Self {
            cols,
            rows,
            primary_rows: blank_rows(rows, cols),
            primary_meta_count: vec![0; rows],
            primary_blank_pending: vec![true; rows],
            primary_head: 0,
            alternate_rows: blank_rows(rows, cols),
            alternate_meta_count: vec![0; rows],
            alternate_blank_pending: vec![true; rows],
            alternate_head: 0,
            primary_wrap: vec![false; rows],
            alternate_wrap: vec![false; rows],
            primary_cursor: CursorState::default(),
            alternate_cursor: CursorState::default(),
            saved_primary: None,
            alternate_active: false,
            cursor_visible: true,
            bracketed_paste: false,
            sync_output: false,
            meta_dirty: false,
            scroll_top: 0,
            scroll_bottom: rows - 1,
            scrollback_rows: (0..max_scrollback).map(|_| Vec::new()).collect(),
            scrollback_meta_count: vec![0; max_scrollback],
            scrollback_blank_pending: vec![true; max_scrollback],
            scrollback_wrap: vec![false; max_scrollback],
            scrollback_head: 0,
            scrollback_len: 0,
            max_scrollback,
            scrollback_byte_limit,
            scrollback_reserved_bytes: 0,
            scrollback_budget,
            dirty: vec![true; rows],
            full_repaint: true,
            revision: TerminalRevision::INITIAL,
            fg: DEFAULT_FG,
            bg: 0,
            attrs: 0,
            clusters: Vec::with_capacity(cluster_limit.min(65_535)),
            cluster_generations: Vec::with_capacity(cluster_limit.min(65_535)),
            cluster_free: Vec::new(),
            cluster_limit: cluster_limit.min(65_535),
            hyperlinks: Vec::with_capacity(hyperlink_limit.min(4095)),
            hyperlink_free: Vec::new(),
            hyperlink_limit: hyperlink_limit.min(4095),
            active_link: None,
            pending_osc_133: Vec::new(),
            title: String::new(),
        }
    }

    /// Returns the grid width in cells.
    #[must_use]
    pub const fn cols(&self) -> u16 {
        self.cols as u16
    }

    /// Returns the grid height in cells.
    #[must_use]
    pub const fn rows(&self) -> u16 {
        self.rows as u16
    }

    /// Returns `true` when the active program enabled bracketed paste mode (`DEC ?2004h`).
    #[must_use]
    pub const fn bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }

    /// Materializes and returns one cell from the active viewport.
    pub fn cell(&mut self, row: u16, col: u16) -> Option<&TermCell> {
        let row = usize::from(row);
        let col = usize::from(col);
        if row >= self.rows || col >= self.cols {
            return None;
        }
        self.materialize_active_row(row);
        self.active_row(row).get(col)
    }

    /// Materializes and returns a complete active viewport row.
    pub fn row(&mut self, row: u16) -> Option<&[TermCell]> {
        let row = usize::from(row);
        if row >= self.rows {
            return None;
        }
        self.materialize_active_row(row);
        Some(self.active_row(row))
    }

    /// Returns the number of retained scrollback rows.
    #[must_use]
    pub const fn scrollback_len(&self) -> usize {
        self.scrollback_len
    }

    /// Returns the scrollback row bytes currently charged to this session.
    #[must_use]
    pub const fn scrollback_resident_bytes(&self) -> usize {
        self.scrollback_reserved_bytes
    }

    /// Returns the configured per-session scrollback byte limit.
    #[must_use]
    pub const fn scrollback_limit_bytes(&self) -> usize {
        self.scrollback_byte_limit
    }

    /// Marks the active viewport for a complete repaint on the next delta.
    pub fn request_full_repaint(&mut self) {
        self.full_repaint = true;
        self.dirty.fill(true);
    }

    /// Packs materialized dirty rows into one immutable revision delta.
    pub fn take_delta(&mut self, base_rev: TerminalRevision) -> Option<GridDelta> {
        if !self.full_repaint && !self.meta_dirty && !self.dirty.iter().any(|value| *value) {
            return None;
        }
        let revision = self.revision.next()?;
        self.revision = revision;
        let meta = TerminalSnapshotMeta::new(revision, self.cols(), self.rows())
            .with_cursor(self.cursor().col as u16, self.cursor().row as u16)
            .with_scrollback_lines(u32::try_from(self.scrollback_len).unwrap_or(u32::MAX))
            .with_alternate_screen(self.alternate_active)
            .with_bracketed_paste(self.bracketed_paste);
        let mut delta = GridDelta::new(base_rev, meta).with_full_repaint(self.full_repaint);
        for row in 0..self.rows {
            if self.full_repaint || self.dirty[row] {
                self.materialize_active_row(row);
                let cells = self.active_row(row);
                let _ = delta.push_dirty_row(row as u16, cells);
                for cell in cells.iter().copied() {
                    if let Some(text) = self.grapheme_text(&cell) {
                        delta.push_grapheme(GraphemeClusterSnapshot {
                            scalar_or_cluster_id: cell.scalar_or_cluster_id,
                            generation: cell.hyperlink_or_cluster_tag,
                            text: text.to_owned(),
                        });
                    }
                }
            }
        }
        for record in self.pending_osc_133.drain(..) {
            delta.push_osc_133(record);
        }
        self.dirty.fill(false);
        self.full_repaint = false;
        self.meta_dirty = false;
        Some(delta)
    }

    /// Resizes screens and reflows primary logical rows marked as wrapped.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let new_cols = usize::from(cols.max(1));
        let new_rows = usize::from(rows.max(1));
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }
        self.reflow_primary(new_cols, new_rows);
        self.resize_alternate(new_cols, new_rows);
        self.cols = new_cols;
        self.rows = new_rows;
        self.scroll_top = 0;
        self.scroll_bottom = new_rows - 1;
        self.dirty = vec![true; new_rows];
        self.full_repaint = true;
        self.rebuild_reference_counts();
    }

    pub(super) fn row_index(&self, logical_row: usize) -> usize {
        let head = if self.alternate_active {
            self.alternate_head
        } else {
            self.primary_head
        };
        (head + logical_row) % self.rows
    }

    pub(super) fn active_row(&self, logical_row: usize) -> &[TermCell] {
        let physical_row = self.row_index(logical_row);
        if self.alternate_active {
            &self.alternate_rows[physical_row]
        } else {
            &self.primary_rows[physical_row]
        }
    }

    pub(super) fn active_row_mut(&mut self, logical_row: usize) -> &mut Vec<TermCell> {
        let physical_row = self.row_index(logical_row);
        if self.alternate_active {
            &mut self.alternate_rows[physical_row]
        } else {
            &mut self.primary_rows[physical_row]
        }
    }

    pub(super) fn active_meta_count(&self, logical_row: usize) -> u32 {
        let physical_row = self.row_index(logical_row);
        if self.alternate_active {
            self.alternate_meta_count[physical_row]
        } else {
            self.primary_meta_count[physical_row]
        }
    }

    pub(super) fn materialize_active_row(&mut self, logical_row: usize) {
        let physical_row = self.row_index(logical_row);
        self.materialize_active_physical(physical_row);
    }

    pub(super) fn materialize_active_physical(&mut self, physical_row: usize) {
        if self.alternate_active {
            if self.alternate_blank_pending[physical_row] {
                self.alternate_rows[physical_row].resize(self.cols, TermCell::BLANK);
                self.alternate_rows[physical_row].fill(TermCell::BLANK);
                self.alternate_blank_pending[physical_row] = false;
                self.alternate_meta_count[physical_row] = 0;
            }
        } else if self.primary_blank_pending[physical_row] {
            self.primary_rows[physical_row].resize(self.cols, TermCell::BLANK);
            self.primary_rows[physical_row].fill(TermCell::BLANK);
            self.primary_blank_pending[physical_row] = false;
            self.primary_meta_count[physical_row] = 0;
        }
    }

    pub(super) fn cursor(&self) -> &CursorState {
        if self.alternate_active {
            &self.alternate_cursor
        } else {
            &self.primary_cursor
        }
    }

    pub(super) fn cursor_mut(&mut self) -> &mut CursorState {
        if self.alternate_active {
            &mut self.alternate_cursor
        } else {
            &mut self.primary_cursor
        }
    }

    pub(super) fn wrap_flags_mut(&mut self) -> &mut [bool] {
        if self.alternate_active {
            &mut self.alternate_wrap
        } else {
            &mut self.primary_wrap
        }
    }

    pub(super) fn mark_row(&mut self, row: usize) {
        if let Some(dirty) = self.dirty.get_mut(row) {
            *dirty = true;
        }
    }

    pub(super) fn rebuild_reference_counts(&mut self) {
        for entry in self.clusters.iter_mut().flatten() {
            entry.refs = 0;
        }
        for entry in self.hyperlinks.iter_mut().flatten() {
            entry.refs = 0;
        }
        for physical in 0..self.rows {
            if !self.primary_blank_pending[physical] {
                for col in 0..self.cols {
                    let cell = self.primary_rows[physical][col];
                    self.retain_cell(cell);
                }
            }
            if !self.alternate_blank_pending[physical] {
                for col in 0..self.cols {
                    let cell = self.alternate_rows[physical][col];
                    self.retain_cell(cell);
                }
            }
        }
        for offset in 0..self.scrollback_len {
            let physical = (self.scrollback_head + offset) % self.max_scrollback;
            if !self.scrollback_blank_pending[physical] {
                for col in 0..self.scrollback_rows[physical].len() {
                    let cell = self.scrollback_rows[physical][col];
                    self.retain_cell(cell);
                }
            }
        }
        self.cluster_free.clear();
        for (index, entry) in self.clusters.iter_mut().enumerate() {
            if entry.as_ref().is_some_and(|value| value.refs == 0) {
                *entry = None;
                self.cluster_free.push(index);
            }
        }
        self.hyperlink_free.clear();
        for (index, entry) in self.hyperlinks.iter_mut().enumerate() {
            if entry.as_ref().is_some_and(|value| value.refs == 0)
                && self.active_link != Some(index)
            {
                *entry = None;
                self.hyperlink_free.push(index);
            }
        }
    }
}

fn blank_rows(rows: usize, cols: usize) -> Vec<Vec<TermCell>> {
    (0..rows).map(|_| vec![TermCell::BLANK; cols]).collect()
}
