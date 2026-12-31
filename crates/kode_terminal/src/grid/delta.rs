// @author kongweiguang

//! Frame delta packing including authoritative primary-screen scrollback rows.

use super::TermGrid;
use crate::{
    GraphemeClusterSnapshot, GridDelta, MAX_DELTA_SCROLLBACK_ROWS, TermCell, TerminalRevision,
    TerminalSnapshotMeta,
};

impl TermGrid {
    /// Marks both the active viewport and retained scrollback tail for publication on the next
    /// frame delta (used on mailbox overwrite, resize, or explicit full sync).
    pub fn request_full_repaint_with_scrollback(&mut self) {
        self.request_full_repaint();
        self.scrollback_needs_snapshot = true;
    }

    /// Packs materialized dirty rows and authoritative scrollback rows into one immutable delta.
    pub fn take_delta(&mut self, base_rev: TerminalRevision) -> Option<GridDelta> {
        let has_scrollback_update = !self.alternate_active
            && (self.scrollback_needs_snapshot || self.scrollback_unpushed > 0);
        if !self.full_repaint
            && !self.meta_dirty
            && !has_scrollback_update
            && !self.dirty.iter().any(|value| *value)
        {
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

        if has_scrollback_update {
            self.pack_scrollback_into_delta(&mut delta);
        }

        for row in 0..self.rows {
            if self.full_repaint || self.dirty[row] {
                self.materialize_active_row(row);
                let cells = self.active_row(row);
                let _ = delta.push_dirty_row(row as u16, cells);
                self.push_row_graphemes(&mut delta, cells);
            }
        }
        for record in self.pending_osc_133.drain(..) {
            delta.push_osc_133(record);
        }
        self.dirty.fill(false);
        self.full_repaint = false;
        self.meta_dirty = false;
        if !self.alternate_active {
            self.scrollback_needs_snapshot = false;
            self.scrollback_unpushed = 0;
        }
        Some(delta)
    }

    fn pack_scrollback_into_delta(&mut self, delta: &mut GridDelta) {
        let is_snapshot =
            self.scrollback_needs_snapshot || self.scrollback_unpushed > MAX_DELTA_SCROLLBACK_ROWS;
        let count = if is_snapshot {
            self.scrollback_len.min(MAX_DELTA_SCROLLBACK_ROWS)
        } else {
            self.scrollback_unpushed
                .min(self.scrollback_len)
                .min(MAX_DELTA_SCROLLBACK_ROWS)
        };
        let start = self.scrollback_len.saturating_sub(count);
        *delta = core::mem::replace(
            delta,
            GridDelta::new(TerminalRevision::INITIAL, *delta.meta()),
        )
        .with_scrollback_start(u32::try_from(start).unwrap_or(u32::MAX))
        .with_scrollback_snapshot(is_snapshot);
        for offset in start..self.scrollback_len {
            let physical = (self.scrollback_head + offset) % self.max_scrollback;
            if self.scrollback_blank_pending[physical] {
                self.scrollback_rows[physical].resize(self.cols, TermCell::BLANK);
                self.scrollback_rows[physical].fill(TermCell::BLANK);
                self.scrollback_blank_pending[physical] = false;
                self.scrollback_meta_count[physical] = 0;
            } else if self.scrollback_rows[physical].len() < self.cols {
                self.scrollback_rows[physical].resize(self.cols, TermCell::BLANK);
            }
            let cells = &self.scrollback_rows[physical][..self.cols];
            if delta.push_scrollback_row(cells) {
                self.push_row_graphemes(delta, cells);
            }
        }
    }

    fn push_row_graphemes(&self, delta: &mut GridDelta, cells: &[TermCell]) {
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
