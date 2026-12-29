// @author kongweiguang
#![deny(unsafe_code)]

//! Controller helpers bridging live `apps/kode` editor operations to `WP-ED-1a`
//! (`RowXLayout`, sticky `f64` vertical goal) and `WP-ED-1b` (`ScrollAnchor`,
//! `ScrollController`, `ScrollMetrics`, and `O(viewport)` row windowing).

use kode_buffer::ByteOffset;
use kode_editor::scroll_anchor::{
    ScrollAnchor, ScrollController, ScrollMetrics, ViewportWindow, compute_viewport_window,
};
use kode_editor::selection_gesture::{RowMetrics, RowXLayout};

use super::super::super::util::floor_utf8_boundary;
use super::super::KodeWorkbench;
use super::super::cursor::line_end_offset;
use crate::workbench_app::font_metrics::mono_cell_width_px;

/// Maximum bytes read from a single logical line when computing `RowXLayout` hit-test geometry.
const MAX_ROW_X_LINE_BYTES: u64 = 16 * 1024;

impl KodeWorkbench {
    /// Builds `RowMetrics` aligned with Kode's active DirectWrite-measured monospace advance
    /// and live font-tier row height.
    #[must_use]
    pub(crate) fn editor_row_metrics(&self, wrap_columns: Option<usize>) -> RowMetrics {
        // The live row height is derived from the configured code font size via the 20/13 ratio;
        // recover that size so fallback hit-testing shares the exact emitted cell advance.
        let font_size = (self.editor_row_height_px() * (13.0 / 20.0)).max(8.0);
        RowMetrics {
            line_height_px: f64::from(self.editor_row_height_px()),
            cell_width_px: f64::from(mono_cell_width_px(font_size)),
            tab_width: 4,
            wrap_columns,
        }
    }

    /// Returns the active editor visual row height in logical pixels, using the canonical
    /// `code_line_height_px(CODE_FONT)` Winc 20/13 baseline until a live tier is synced.
    #[must_use]
    pub(crate) fn editor_row_height_px(&self) -> f32 {
        if self.editor_row_height_px.is_finite() && self.editor_row_height_px > 0.0 {
            self.editor_row_height_px
        } else {
            crate::theme::metrics::code_line_height_px(
                crate::workbench_app::chrome::tokens::CODE_FONT,
            )
        }
    }

    /// Updates the live editor visual row height from the active `editor.fontSize` tier.
    pub(crate) fn set_editor_row_height_px(&mut self, row_height_px: f32) {
        if row_height_px.is_finite() && row_height_px > 0.0 {
            self.editor_row_height_px = row_height_px;
        }
    }

    /// Reads the bounded UTF-8 text of one 1-based line for `RowXLayout` and gesture math.
    #[must_use]
    pub(crate) fn line_text_for_view(&self, line_number_1based: u64) -> Option<String> {
        let (start, end) = self.line_byte_range_for_view(line_number_1based)?;
        let tab = self.active_tab()?;
        let clamped_end = end.min(start.saturating_add(MAX_ROW_X_LINE_BYTES));
        let bytes = tab
            .buffer()
            .read_range(ByteOffset(start), ByteOffset(clamped_end))
            .ok()?;
        String::from_utf8(bytes).ok()
    }

    /// Resolves a horizontal pixel coordinate inside a visible line segment using `RowXLayout`
    /// so CJK double-width glyphs, 4-column tabs, and soft-wrapped segments use half-cell affinity.
    ///
    /// The returned byte offset is relative to the line start and already includes the active
    /// horizontal scroll slice so fallback hit-testing cannot double-count `scroll_col`.
    #[must_use]
    pub(crate) fn row_byte_at_x(
        &self,
        line_number_1based: u64,
        seg_idx: usize,
        rel_x_px: f64,
        metrics: RowMetrics,
    ) -> Option<usize> {
        let text = self.line_text_for_view(line_number_1based)?;
        if let Some(wrap_cols) = metrics.wrap_columns {
            let breaks = kode_editor::view::word_wrap::compute_word_wrap_breaks(
                &text,
                wrap_cols.max(1),
                metrics.tab_width.max(1),
            );
            let cell_w = metrics.cell_width_px.max(1.0);
            let target_col = (rel_x_px.max(0.0) / cell_w).round() as usize;
            return Some(kode_editor::view::word_wrap::visual_col_to_doc_byte(
                &text,
                &breaks,
                seg_idx,
                target_col,
                metrics.tab_width.max(1),
            ));
        }
        let scroll_base = self
            .line_scroll_byte_offset(line_number_1based)
            .unwrap_or(0)
            .min(text.len());
        let slice = text.get(scroll_base..)?;
        let layout = RowXLayout::build(slice, metrics);
        Some(scroll_base.saturating_add(layout.byte_at_x(seg_idx, rel_x_px.max(0.0))))
    }

    /// Builds `f64` `ScrollMetrics` for the active document using visual wrapped row counts when
    /// `wrap_columns` is `Some`.
    #[must_use]
    pub(crate) fn editor_scroll_metrics_for_wrap(
        &self,
        visible_lines: u64,
        viewport_width_px: f64,
        wrap_columns: Option<usize>,
        tab_width: usize,
    ) -> ScrollMetrics {
        let total_rows = self
            .active_visual_row_count(wrap_columns, tab_width)
            .max(1);
        let lh = f64::from(self.editor_row_height_px());
        let vh = (visible_lines.max(1) as f64) * lh;
        ScrollMetrics {
            total_rows,
            line_height_px: lh,
            viewport_height_px: vh,
            max_line_width_px: if wrap_columns.is_some() {
                0.0
            } else {
                viewport_width_px.max(0.0)
            },
            viewport_width_px: viewport_width_px.max(0.0),
            overscroll_fraction: 0.0,
        }
    }

    /// Builds `f64` `ScrollMetrics` for the active document without `f32` precision loss on
    /// multi-hundred-thousand-line files.
    #[must_use]
    pub(crate) fn editor_scroll_metrics(
        &self,
        visible_lines: u64,
        viewport_width_px: f64,
    ) -> ScrollMetrics {
        self.editor_scroll_metrics_for_wrap(visible_lines, viewport_width_px, None, 4)
    }

    /// Constructs a `ScrollController` synchronized to the active view's unified scroll value.
    #[must_use]
    pub(crate) fn active_scroll_controller(&self, visible_lines: u64) -> ScrollController {
        let metrics = self.editor_scroll_metrics(visible_lines, 0.0);
        let view = self.active_view_state();
        let top_px =
            (view.scroll_line as f64) * metrics.line_height_px + view.scroll_sub_line_px.max(0.0);
        let mut ctrl = ScrollController::new(metrics);
        ctrl.scroll_to_top_px(top_px);
        ctrl
    }

    /// Scrolls the active view to an exact `f64` vertical pixel offset via `ScrollController`.
    ///
    /// `scroll_line + scroll_sub_line_px` is the single per-view scroll source of truth.
    /// Returns `(line_or_subline_changed, clamped_sub_line_offset_px)`.
    pub(crate) fn scroll_active_to_top_px(
        &mut self,
        y_px: f64,
        visible_lines: u64,
    ) -> (bool, f64) {
        let Some(view_id) = self.registry.active_view() else {
            return (false, 0.0);
        };
        let mut state = self.active_view_state();
        let prev_line = state.scroll_line;
        let prev_sub = state.scroll_sub_line_px;
        let metrics = self.editor_scroll_metrics(visible_lines, 0.0);
        let mut ctrl = ScrollController::new(metrics);
        ctrl.scroll_to_top_px(y_px);
        let anchor = ctrl.anchor();
        let max_scroll_line = metrics.total_rows.saturating_sub(1);
        state.scroll_line = anchor.anchor_line.min(max_scroll_line);
        let next_sub = anchor.sub_line_offset_px.max(0.0);
        state.scroll_sub_line_px = next_sub;
        let changed = state.scroll_line != prev_line || (next_sub - prev_sub).abs() > 0.01;
        self.view_states.insert(view_id, state);
        (changed, next_sub)
    }

    /// Smoothly scrolls the active view by an `f64` pixel delta using visual row counts when
    /// `wrap_columns` is `Some` (locking `scroll_col = 0`).
    ///
    /// Wired from `input/editor/pointer/session.rs` at Gate 2 after DD-07 lands.
    #[cfg(test)]
    pub(crate) fn scroll_active_by_px_for_wrap(
        &mut self,
        dy_px: f64,
        visible_lines: u64,
        wrap_columns: Option<usize>,
        tab_width: usize,
    ) -> (bool, f64) {
        let Some(view_id) = self.registry.active_view() else {
            return (false, 0.0);
        };
        let metrics = self.editor_scroll_metrics_for_wrap(visible_lines, 0.0, wrap_columns, tab_width);
        let mut state = self.active_view_state();
        let prev_line = state.scroll_line;
        let prev_sub = state.scroll_sub_line_px;
        let top_px = (state.scroll_line as f64) * metrics.line_height_px
            + state.scroll_sub_line_px.max(0.0);
        let mut ctrl = ScrollController::new(metrics);
        ctrl.scroll_to_top_px(top_px);
        ctrl.scroll_by(0.0, dy_px);
        let anchor = ctrl.anchor();
        let max_scroll_line = metrics.total_rows.saturating_sub(1);
        state.scroll_line = anchor.anchor_line.min(max_scroll_line);
        let next_sub = anchor.sub_line_offset_px.max(0.0);
        state.scroll_sub_line_px = next_sub;
        if wrap_columns.is_some() {
            state.scroll_col = 0;
        }
        let changed = state.scroll_line != prev_line || (next_sub - prev_sub).abs() > 0.01;
        self.view_states.insert(view_id, state);
        (changed, next_sub)
    }

    /// Smoothly scrolls the active view by an `f64` pixel delta (wheel / precision touchpad).
    pub(crate) fn scroll_active_by_px(&mut self, dy_px: f64, visible_lines: u64) -> (bool, f64) {
        let mut ctrl = self.active_scroll_controller(visible_lines);
        ctrl.scroll_by(0.0, dy_px);
        self.scroll_active_to_top_px(ctrl.scroll_top_px(), visible_lines)
    }

    /// Scrolls the active view by fractional lines using the same unified scroll value as wheel
    /// and touchpad input; returns `(changed, next_sub_line_px)`.
    pub(crate) fn scroll_active_by_lines(
        &mut self,
        delta_lines: f64,
        visible_lines: u64,
    ) -> (bool, f64) {
        if !delta_lines.is_finite() || delta_lines == 0.0 {
            return (false, self.active_view_state().scroll_sub_line_px);
        }
        let row_h = f64::from(self.editor_row_height_px());
        let mut ctrl = self.active_scroll_controller(visible_lines);
        ctrl.scroll_by(0.0, delta_lines * row_h);
        self.scroll_active_to_top_px(ctrl.scroll_top_px(), visible_lines)
    }

    /// Computes the strictly bounded `O(viewport)` visible row slice for the active document.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_viewport_window_f64(
        &self,
        sub_line_px: f64,
        visible_lines: u64,
    ) -> ViewportWindow {
        let metrics = self.editor_scroll_metrics(visible_lines, 0.0);
        let view = self.active_view_state();
        let anchor = ScrollAnchor {
            anchor_byte: ByteOffset::ZERO,
            anchor_line: view.scroll_line,
            sub_line_offset_px: sub_line_px,
            offset_x_px: 0.0,
            affinity: kode_editor::view::AnchorAffinity::Start,
        };
        compute_viewport_window(anchor.to_scroll_top_px(metrics.line_height_px), metrics)
    }

    /// Moves or extends the active cursor vertically while preserving a sticky `f64` pixel X goal
    /// computed through `RowXLayout` across empty, short, CJK, and tab-indented lines.
    pub(crate) fn move_or_extend_vertical_with_goal(
        &mut self,
        delta_line: i64,
        extend: bool,
        metrics: RowMetrics,
        preferred_x_px: &mut Option<f64>,
    ) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        if delta_line == 0 {
            return;
        }
        let mut state = self.active_view_state();
        if extend {
            state.set_selection_from_current();
        } else {
            state.clear_selection();
        }
        let next_offset = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let buffer = tab.buffer();
            let current = floor_utf8_boundary(buffer, state.offset.min(buffer.len())).unwrap_or(0);
            let cur_line = buffer
                .offset_to_line_col(ByteOffset(current))
                .map_or(0, |pos| pos.line);
            let cur_start = buffer
                .line_to_offset(cur_line)
                .unwrap_or(ByteOffset::ZERO)
                .0;
            let cur_end = line_end_offset(buffer, cur_line, cur_start)
                .min(cur_start.saturating_add(MAX_ROW_X_LINE_BYTES));
            let cur_text = buffer
                .read_range(ByteOffset(cur_start), ByteOffset(cur_end))
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .unwrap_or_default();
            let cur_layout = RowXLayout::build(&cur_text, metrics);
            let local_cur = current.saturating_sub(cur_start) as usize;
            let (_, cur_x) = cur_layout.position_at_byte(local_cur.min(cur_text.len()));
            let goal_x = preferred_x_px.unwrap_or(cur_x);
            *preferred_x_px = Some(goal_x);

            let max_line = buffer.line_count().saturating_sub(1);
            let target_line = if delta_line < 0 {
                cur_line.saturating_sub(delta_line.unsigned_abs())
            } else {
                cur_line.saturating_add(delta_line as u64).min(max_line)
            };
            let dst_start = buffer
                .line_to_offset(target_line)
                .unwrap_or(ByteOffset::ZERO)
                .0;
            let dst_end = line_end_offset(buffer, target_line, dst_start)
                .min(dst_start.saturating_add(MAX_ROW_X_LINE_BYTES));
            let dst_text = buffer
                .read_range(ByteOffset(dst_start), ByteOffset(dst_end))
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .unwrap_or_default();
            let dst_layout = RowXLayout::build(&dst_text, metrics);
            let dst_local = dst_layout.byte_at_x(0, goal_x);
            floor_utf8_boundary(buffer, dst_start.saturating_add(dst_local as u64))
                .unwrap_or(dst_start)
        };
        self.view_states.insert(view_id, state);
        self.set_active_cursor_offset_inner(next_offset, None);
    }
}

/// Ensures unused imports remain clean when compiled without tests.
#[cfg(not(test))]
const _: fn() = || {
    let _ = (
        ScrollAnchor::origin,
        compute_viewport_window,
        size_of::<ViewportWindow>,
    );
};
