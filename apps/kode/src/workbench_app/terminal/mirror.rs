// @author kongweiguang
#![deny(unsafe_code)]

//! Client-side bounded terminal screen mirror, aligned ANSI style runs, and view projection.

use kode_terminal::{GridDelta, TerminalRevision, ViewportScrollState};

use super::style_runs::{AnsiStyleRun, decode_row_cells_styled};
pub(crate) use super::view_types::{
    ApplyOutcome, TerminalScreenView, TerminalTabView, VisibleWindow,
};

/// Maximum historical scrollback lines retained in the UI mirror to bound text cache usage.
pub(crate) const MAX_SCROLLBACK_LINES: usize = 200;

/// Client-side mirror of one terminal session's active grid and bounded scrollback history.
///
/// Stores scrollback lines and live screen rows contiguously inside `lines`, with `style_runs`
/// kept strictly 1-to-1 in lockstep so text and ANSI byte spans never drift across scrollback
/// promotion, resize, or alternate-screen transitions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TermScreenMirror {
    cols: u16,
    rows: u16,
    cursor_col: u16,
    cursor_row: u16,
    last_revision: TerminalRevision,
    lines: Vec<String>,
    style_runs: Vec<Vec<AnsiStyleRun>>,
    scroll_state: ViewportScrollState,
    saved_primary_scrollback: Vec<String>,
    saved_primary_style_runs: Vec<Vec<AnsiStyleRun>>,
    saved_primary_cols: u16,
    saved_primary_scroll_offset: usize,
    saved_primary_scrollback_lines: u32,
    last_scrollback_lines: u32,
    alternate_screen: bool,
    bracketed_paste: bool,
    has_applied_frame: bool,
}

impl TermScreenMirror {
    /// Creates an empty screen mirror sized to at least `1x1`.
    pub(crate) fn new(cols: u16, rows: u16) -> Self {
        let safe_cols = cols.max(1);
        let safe_rows = rows.max(1);
        let row_count = usize::from(safe_rows);
        Self {
            cols: safe_cols,
            rows: safe_rows,
            cursor_col: 0,
            cursor_row: 0,
            last_revision: TerminalRevision::INITIAL,
            lines: vec![String::new(); row_count],
            style_runs: vec![Vec::new(); row_count],
            scroll_state: ViewportScrollState::new(false),
            saved_primary_scrollback: Vec::new(),
            saved_primary_style_runs: Vec::new(),
            saved_primary_cols: safe_cols,
            saved_primary_scroll_offset: 0,
            saved_primary_scrollback_lines: 0,
            last_scrollback_lines: 0,
            alternate_screen: false,
            bracketed_paste: false,
            has_applied_frame: false,
        }
    }

    /// Returns the mirrored grid width in terminal cell columns.
    #[cfg(test)]
    pub(crate) const fn cols(&self) -> u16 {
        self.cols
    }

    /// Returns the mirrored visible screen height in rows.
    #[cfg(test)]
    pub(crate) const fn rows(&self) -> u16 {
        self.rows
    }

    /// Returns the mirrored visible screen height as `usize` for viewport scroll calculations.
    pub(crate) const fn screen_rows(&self) -> usize {
        self.rows as usize
    }

    /// Returns the active cursor column (`0..cols`).
    #[cfg(test)]
    pub(crate) const fn cursor_col(&self) -> u16 {
        self.cursor_col
    }

    /// Returns the active cursor row (`0..rows`).
    #[cfg(test)]
    pub(crate) const fn cursor_row(&self) -> u16 {
        self.cursor_row
    }

    /// Returns the latest applied `TerminalRevision`.
    #[cfg(test)]
    pub(crate) const fn last_revision(&self) -> TerminalRevision {
        self.last_revision
    }

    /// Returns total lines retained across scrollback history and active screen rows.
    pub(crate) fn total_lines(&self) -> usize {
        self.lines.len()
    }

    /// Returns the decoded text of one absolute row (`0..total_lines()`).
    pub(crate) fn line_at(&self, abs_row: usize) -> Option<&str> {
        self.lines.get(abs_row).map(String::as_str)
    }

    /// Returns the number of scrollback lines retained before the active screen region.
    #[cfg(test)]
    pub(crate) fn scrollback_len(&self) -> usize {
        self.lines.len().saturating_sub(usize::from(self.rows))
    }

    /// Returns whether `DEC ?2004h` bracketed-paste framing is enabled for this session.
    pub(crate) const fn is_bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }

    /// Returns this session's independent scrollback offset from live output.
    pub(crate) const fn scroll_offset(&self) -> usize {
        self.scroll_state.offset_from_bottom()
    }

    /// Resets the scrollback view offset straight back to live bottom output.
    pub(crate) fn snap_to_bottom(&mut self) -> bool {
        let changed = !self.scroll_state.is_at_bottom();
        self.scroll_state.snap_on_user_input();
        changed
    }

    /// Jumps the scrollback view offset to the oldest retained line, clamped to `visible`.
    pub(crate) fn scroll_to_top(&mut self, visible: usize) -> bool {
        let total = self.lines.len();
        if visible == 0 || total <= visible {
            let changed = !self.scroll_state.is_at_bottom();
            self.set_scroll_offset(0, 0);
            return changed;
        }
        let max_offset = total.saturating_sub(visible);
        let prev = self.scroll_state.offset_from_bottom();
        self.set_scroll_offset(max_offset, max_offset);
        self.scroll_state.offset_from_bottom() != prev
    }

    /// Clears retained scrollback history while keeping active screen rows and style runs aligned.
    pub(crate) fn clear_scrollback(&mut self) -> bool {
        let prefix = self.screen_start();
        let had_offset = !self.scroll_state.is_at_bottom();
        if prefix == 0 && !had_offset && self.saved_primary_scrollback.is_empty() {
            return false;
        }
        if prefix > 0 {
            self.lines.drain(0..prefix);
            self.style_runs.drain(0..prefix);
        }
        self.saved_primary_scrollback.clear();
        self.saved_primary_style_runs.clear();
        self.saved_primary_scroll_offset = 0;
        self.saved_primary_scrollback_lines = 0;
        self.set_scroll_offset(0, 0);
        debug_assert_eq!(self.lines.len(), self.style_runs.len());
        true
    }

    /// Clears retained scrollback and visible buffer rows, resetting the cursor to `(0, 0)`.
    pub(crate) fn clear_buffer(&mut self) -> bool {
        let had = self.clear_scrollback() || self.cursor_col != 0 || self.cursor_row != 0 || self.lines.iter().any(|l| !l.is_empty());
        if had { self.reset_buffers(usize::from(self.rows)); self.cursor_col = 0; self.cursor_row = 0; }
        had
    }

    /// Scrolls this session's history; wheel up (`delta < 0`) moves back, down returns to live.
    pub(crate) fn scroll_by(&mut self, delta: i64, visible: usize) -> bool {
        let total = self.lines.len();
        if visible == 0 || total <= visible {
            let changed = !self.scroll_state.is_at_bottom();
            self.set_scroll_offset(0, 0);
            return changed;
        }
        let max_offset = total.saturating_sub(visible);
        let prev = self.scroll_state.offset_from_bottom();
        self.set_scroll_offset(prev.min(max_offset), max_offset);
        if delta < 0 {
            self.scroll_state.scroll_up(delta.unsigned_abs() as usize);
        } else if delta > 0 {
            self.scroll_state.scroll_down(delta as usize);
        }
        self.scroll_state.offset_from_bottom() != prev
    }

    /// Replaces `scroll_state` with an explicit offset clamped to `max_scrollback`.
    fn set_scroll_offset(&mut self, offset: usize, max_scrollback: usize) {
        let mut next = ViewportScrollState::new(false);
        next.on_lines_appended(0, max_scrollback);
        next.scroll_up(offset.min(max_scrollback));
        self.scroll_state = next;
    }

    /// Returns whether the mirror currently represents an alternate screen buffer.
    #[cfg(test)]
    pub(crate) const fn is_alternate_screen(&self) -> bool {
        self.alternate_screen
    }

    /// Returns the active screen rows (excluding retained scrollback history).
    #[cfg(test)]
    pub(crate) fn screen_lines(&self) -> &[String] {
        let start = self.screen_start();
        &self.lines[start..]
    }

    /// Returns aligned ANSI style runs for the active screen rows.
    #[cfg(test)]
    pub(crate) fn screen_style_runs(&self) -> &[Vec<AnsiStyleRun>] {
        let start = self.screen_start();
        &self.style_runs[start..]
    }

    /// Applies one immutable `GridDelta` published by the PTY worker.
    ///
    /// Returns `false` without mutating state when `delta.base_revision()` does not match
    /// `self.last_revision` and `delta.is_full_repaint()` is `false`, signaling the caller to
    /// invoke `session.request_full_sync()`.
    #[cfg(test)]
    pub(crate) fn apply_delta(&mut self, delta: &GridDelta) -> bool {
        self.apply_delta_with_invalidation(delta).applied
    }

    /// Applies one immutable `GridDelta` and reports whether active selection must be cleared.
    pub(crate) fn apply_delta_with_invalidation(&mut self, delta: &GridDelta) -> ApplyOutcome {
        if delta.base_revision() != self.last_revision && !delta.is_full_repaint() {
            return ApplyOutcome {
                applied: false,
                invalidate_selection: false,
            };
        }
        let meta = delta.meta();
        let new_cols = meta.cols().max(1);
        let new_rows = meta.rows().max(1);
        let invalidate_selection = self.has_applied_frame
            && (new_cols != self.cols
                || new_rows != self.rows
                || meta.is_alternate_screen() != self.alternate_screen);

        let new_rows_usize = usize::from(new_rows);
        let old_rows_usize = usize::from(self.rows);
        let scrollback_delta = meta
            .scrollback_lines()
            .saturating_sub(self.last_scrollback_lines) as usize;
        let height_shrank_rows = old_rows_usize.saturating_sub(new_rows_usize);
        let full_screen_update =
            delta.is_full_repaint() || delta.dirty_rows().len() == new_rows_usize;
        let same_width_primary = self.has_applied_frame
            && !self.alternate_screen
            && !meta.is_alternate_screen()
            && new_cols == self.cols
            && full_screen_update
            && meta.scrollback_lines() > 0;
        let promote_rows = if same_width_primary {
            scrollback_delta.max(height_shrank_rows).min(old_rows_usize)
        } else {
            0
        };

        if promote_rows > 0 {
            let max_prefix = MAX_SCROLLBACK_LINES.min(meta.scrollback_lines() as usize);
            self.promote_top_rows_to_scrollback(promote_rows, new_rows_usize, max_prefix);
            let max_scroll = self.screen_start();
            self.scroll_state.on_lines_appended(promote_rows, max_scroll);
        } else {
            self.reconcile_resized_region(delta);
        }

        let screen_start = self.lines.len().saturating_sub(new_rows_usize);
        if delta.is_full_repaint() {
            for row in &mut self.lines[screen_start..] {
                row.clear();
            }
            for runs in &mut self.style_runs[screen_start..] {
                runs.clear();
            }
        }
        for (slot, &row_index) in delta.dirty_rows().iter().enumerate() {
            let row_usize = usize::from(row_index);
            if row_usize >= new_rows_usize {
                continue;
            }
            if let Some(cells) = delta.dirty_row_cells(slot) {
                let (text, runs) = decode_row_cells_styled(cells, delta);
                self.lines[screen_start + row_usize] = text;
                self.style_runs[screen_start + row_usize] = runs;
            }
        }

        self.cols = new_cols;
        self.rows = new_rows;
        self.cursor_col = meta.cursor_col();
        self.cursor_row = meta.cursor_row();
        self.last_revision = delta.target_revision();
        self.last_scrollback_lines = meta.scrollback_lines();
        self.alternate_screen = meta.is_alternate_screen();
        self.bracketed_paste = meta.is_bracketed_paste();
        self.has_applied_frame = true;
        debug_assert_eq!(self.lines.len(), self.style_runs.len());
        ApplyOutcome {
            applied: true,
            invalidate_selection,
        }
    }

    /// Returns a bounded slice of lines to render and the cursor `(row, col)` inside that slice.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "compatibility accessor kept for terminal mirror tests"
        )
    )]
    pub(crate) fn visible_lines(
        &self,
        scroll_offset: usize,
        max_rows: usize,
    ) -> (&[String], Option<(usize, usize)>) {
        let window = self.visible_window(scroll_offset, max_rows);
        (window.lines, window.cursor)
    }

    /// Returns a bounded window of lines, aligned style runs, first absolute row, and cursor.
    pub(crate) fn visible_window(
        &self,
        scroll_offset: usize,
        max_rows: usize,
    ) -> VisibleWindow<'_> {
        let total = self.lines.len();
        if max_rows == 0 || total == 0 {
            return VisibleWindow {
                first_abs_row: 0,
                lines: &[],
                style_runs: &[],
                cursor: None,
            };
        }
        let screen_rows = usize::from(self.rows);
        let screen_start = total.saturating_sub(screen_rows);
        let abs_cursor_row = screen_start
            .saturating_add(usize::from(self.cursor_row))
            .min(total - 1);

        let (start, end) = if scroll_offset > 0 {
            let clamped_offset = scroll_offset.min(total.saturating_sub(max_rows));
            let end = total.saturating_sub(clamped_offset);
            let start = end.saturating_sub(max_rows);
            (start, end)
        } else if total <= max_rows {
            (0, total)
        } else if max_rows >= screen_rows {
            (total.saturating_sub(max_rows), total)
        } else {
            let end = abs_cursor_row
                .saturating_add(1)
                .max(screen_start.saturating_add(max_rows))
                .min(total);
            let start = end.saturating_sub(max_rows);
            (start, end)
        };

        let cursor = (abs_cursor_row >= start && abs_cursor_row < end)
            .then(|| (abs_cursor_row - start, usize::from(self.cursor_col)));
        VisibleWindow {
            first_abs_row: start,
            lines: &self.lines[start..end],
            style_runs: &self.style_runs[start..end],
            cursor,
        }
    }

    /// Computes the starting index of the active screen region within `self.lines`.
    fn screen_start(&self) -> usize {
        self.lines.len().saturating_sub(usize::from(self.rows))
    }

    /// Resizes both `lines` and `style_runs` together so lengths can never drift.
    fn resize_buffers(&mut self, new_len: usize) {
        self.lines.resize_with(new_len, String::new);
        self.style_runs.resize_with(new_len, Vec::new);
    }

    /// Truncates both `lines` and `style_runs` together.
    fn truncate_buffers(&mut self, new_len: usize) {
        self.lines.truncate(new_len);
        self.style_runs.truncate(new_len);
    }

    /// Clears both `lines` and `style_runs` and allocates `new_rows` blank screen slots.
    fn reset_buffers(&mut self, new_rows: usize) {
        self.lines.clear();
        self.style_runs.clear();
        self.resize_buffers(new_rows);
    }

    /// Promotes displaced top rows into the bounded scrollback prefix and allocates fresh screen rows.
    fn promote_top_rows_to_scrollback(
        &mut self,
        retain_from_screen: usize,
        new_rows: usize,
        max_prefix: usize,
    ) {
        let old_screen_start = self.screen_start();
        let new_prefix_len = old_screen_start.saturating_add(retain_from_screen);
        self.truncate_buffers(new_prefix_len);
        let cap = max_prefix.min(MAX_SCROLLBACK_LINES);
        if self.lines.len() > cap {
            let overflow = self.lines.len() - cap;
            self.lines.drain(0..overflow);
            self.style_runs.drain(0..overflow);
        }
        let target_len = self.lines.len().saturating_add(new_rows);
        self.resize_buffers(target_len);
    }

    /// Reconciles retained scrollback against resized grid metadata and alt-screen transitions.
    fn reconcile_resized_region(&mut self, delta: &GridDelta) {
        let meta = delta.meta();
        let new_cols = meta.cols().max(1);
        let new_rows = usize::from(meta.rows().max(1));
        if !self.alternate_screen && meta.is_alternate_screen() {
            let prefix_end = self.screen_start().min(MAX_SCROLLBACK_LINES);
            self.saved_primary_scrollback = self.lines[..prefix_end].to_vec();
            self.saved_primary_style_runs = self.style_runs[..prefix_end].to_vec();
            self.saved_primary_cols = self.cols;
            self.saved_primary_scroll_offset = self.scroll_state.offset_from_bottom();
            self.saved_primary_scrollback_lines = self.last_scrollback_lines;
            self.reset_buffers(new_rows);
            self.set_scroll_offset(0, 0);
            return;
        }
        if self.alternate_screen && !meta.is_alternate_screen() {
            let saved_lines = std::mem::take(&mut self.saved_primary_scrollback);
            let saved_runs = std::mem::take(&mut self.saved_primary_style_runs);
            if new_cols == self.saved_primary_cols && meta.scrollback_lines() > 0 {
                let shrunk_by =
                    self.saved_primary_scrollback_lines
                        .saturating_sub(meta.scrollback_lines()) as usize;
                let keep = saved_lines
                    .len()
                    .saturating_sub(shrunk_by)
                    .min((meta.scrollback_lines() as usize).min(MAX_SCROLLBACK_LINES));
                self.lines = saved_lines.into_iter().take(keep).collect();
                self.style_runs = saved_runs.into_iter().take(keep).collect();
                self.resize_buffers(keep.saturating_add(new_rows));
                self.set_scroll_offset(self.saved_primary_scroll_offset.min(keep), keep);
            } else {
                self.reset_buffers(new_rows);
                self.set_scroll_offset(0, 0);
            }
            self.saved_primary_scroll_offset = 0;
            self.saved_primary_scrollback_lines = 0;
            return;
        }
        if new_cols != self.cols {
            self.saved_primary_scrollback.clear();
            self.saved_primary_style_runs.clear();
            self.reset_buffers(new_rows);
            self.set_scroll_offset(0, 0);
            return;
        }
        let current_prefix = self.screen_start();
        let keep = if meta.is_alternate_screen() {
            0
        } else {
            let shrunk_by = self.last_scrollback_lines.saturating_sub(meta.scrollback_lines()) as usize;
            let after_shrink = current_prefix.saturating_sub(shrunk_by);
            let target_prefix = (meta.scrollback_lines() as usize).min(MAX_SCROLLBACK_LINES);
            after_shrink.min(target_prefix)
        };
        if !delta.is_full_repaint() && new_rows == usize::from(self.rows) {
            if keep < current_prefix {
                let remove = current_prefix - keep;
                self.lines.drain(0..remove);
                self.style_runs.drain(0..remove);
                self.set_scroll_offset(self.scroll_state.offset_from_bottom().min(keep), keep);
            }
            return;
        }
        self.truncate_buffers(keep);
        self.resize_buffers(keep.saturating_add(new_rows));
        if new_rows != usize::from(self.rows) || keep < current_prefix {
            self.set_scroll_offset(self.scroll_state.offset_from_bottom().min(keep), keep);
        }
    }
}
