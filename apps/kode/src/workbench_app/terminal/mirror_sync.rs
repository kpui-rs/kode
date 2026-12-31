// @author kongweiguang
#![deny(unsafe_code)]

//! Authoritative scrollback synchronization from `GridDelta` into `TermScreenMirror`.

use kode_terminal::GridDelta;

use super::mirror::{MAX_SCROLLBACK_LINES, TermScreenMirror};
use super::style_runs::{AnsiStyleRun, decode_row_cells_styled};

impl TermScreenMirror {
    /// Applies scrollback rows carried directly in `delta` so fast bursts and width resizes
    /// never lose history between UI frames.
    ///
    /// Returns `true` when `delta` carried authoritative scrollback state (snapshot or appended
    /// rows), or `false` when the caller should fall back to legacy heuristic reconciliation.
    pub(super) fn apply_authoritative_scrollback(&mut self, delta: &GridDelta) -> bool {
        let count = delta.scrollback_row_count();
        let is_snapshot = delta.is_scrollback_snapshot();
        if !is_snapshot && count == 0 {
            return false;
        }
        let meta = delta.meta();
        let new_cols = meta.cols().max(1);
        let new_rows = usize::from(meta.rows().max(1));
        if meta.is_alternate_screen() {
            return false;
        }

        let (mut incoming_lines, mut incoming_runs) = decode_scrollback_rows(delta, count);
        let old_screen_start = self.screen_start();
        let old_rows = usize::from(self.rows_raw());
        let prev_screen_lines = if !delta.is_full_repaint()
            && new_rows == old_rows
            && new_cols == self.cols_raw()
        {
            Some((
                self.lines[old_screen_start..].to_vec(),
                self.style_runs[old_screen_start..].to_vec(),
            ))
        } else {
            None
        };

        let same_width_primary = self.has_applied_frame
            && !self.alternate_screen
            && new_cols == self.cols_raw();
        let can_append = same_width_primary
            && !is_snapshot
            && delta.scrollback_start() == self.last_scrollback_lines;
        let prev_sb = self.last_scrollback_lines;
        let next_sb = meta.scrollback_lines();

        if can_append {
            let mut lines = self.lines[..old_screen_start].to_vec();
            let mut runs = self.style_runs[..old_screen_start].to_vec();
            lines.append(&mut incoming_lines);
            runs.append(&mut incoming_runs);
            trim_prefix_to_cap(&mut lines, &mut runs, MAX_SCROLLBACK_LINES);
            let new_prefix_len = lines.len();
            append_screen_slots(&mut lines, &mut runs, new_rows, prev_screen_lines);
            self.replace_buffers(lines, runs);
            self.scroll_state.on_lines_appended(count, new_prefix_len);
            return true;
        }

        if new_cols != self.cols_raw() {
            self.saved_primary_scrollback.clear();
            self.saved_primary_style_runs.clear();
            self.saved_primary_scroll_offset = 0;
            self.saved_primary_scrollback_lines = 0;
        }
        trim_prefix_to_cap(&mut incoming_lines, &mut incoming_runs, MAX_SCROLLBACK_LINES);
        let new_prefix_len = incoming_lines.len();
        append_screen_slots(
            &mut incoming_lines,
            &mut incoming_runs,
            new_rows,
            prev_screen_lines,
        );
        self.replace_buffers(incoming_lines, incoming_runs);

        if same_width_primary && next_sb > prev_sb && self.scroll_offset() > 0 {
            let appended = next_sb.saturating_sub(prev_sb) as usize;
            self.scroll_state.on_lines_appended(appended, new_prefix_len);
        } else {
            let clamped = self.scroll_offset().min(new_prefix_len);
            self.set_scroll_offset_sync(clamped, new_prefix_len);
        }
        true
    }

    /// Legacy fallback for synthetic deltas that carry only `meta.scrollback_lines()` without
    /// embedded scrollback row payloads.
    pub(super) fn apply_legacy_scrollback_delta(&mut self, delta: &GridDelta) {
        let meta = delta.meta();
        let new_cols = meta.cols().max(1);
        let new_rows_usize = usize::from(meta.rows().max(1));
        let old_rows_usize = usize::from(self.rows_raw());
        let scrollback_delta = meta
            .scrollback_lines()
            .saturating_sub(self.last_scrollback_lines) as usize;
        let height_shrank_rows = old_rows_usize.saturating_sub(new_rows_usize);
        let full_screen_update =
            delta.is_full_repaint() || delta.dirty_rows().len() == new_rows_usize;
        let same_width_primary = self.has_applied_frame
            && !self.alternate_screen
            && !meta.is_alternate_screen()
            && new_cols == self.cols_raw()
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
    }
}

fn decode_scrollback_rows(
    delta: &GridDelta,
    count: usize,
) -> (Vec<String>, Vec<Vec<AnsiStyleRun>>) {
    let mut lines = Vec::with_capacity(count);
    let mut runs = Vec::with_capacity(count);
    for slot in 0..count {
        if let Some(cells) = delta.scrollback_row_cells(slot) {
            let (text, row_runs) = decode_row_cells_styled(cells, delta);
            lines.push(text);
            runs.push(row_runs);
        }
    }
    (lines, runs)
}

fn trim_prefix_to_cap(lines: &mut Vec<String>, runs: &mut Vec<Vec<AnsiStyleRun>>, cap: usize) {
    if lines.len() > cap {
        let overflow = lines.len() - cap;
        lines.drain(0..overflow);
        runs.drain(0..overflow);
    }
}

fn append_screen_slots(
    lines: &mut Vec<String>,
    runs: &mut Vec<Vec<AnsiStyleRun>>,
    new_rows: usize,
    preserved: Option<(Vec<String>, Vec<Vec<AnsiStyleRun>>)>,
) {
    if let Some((mut screen_lines, mut screen_runs)) = preserved {
        lines.append(&mut screen_lines);
        runs.append(&mut screen_runs);
    } else {
        lines.resize_with(lines.len().saturating_add(new_rows), String::new);
        runs.resize_with(runs.len().saturating_add(new_rows), Vec::new);
    }
}
