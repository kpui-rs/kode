// @author kongweiguang
#![deny(unsafe_code)]

//! Anchor-based `f64` editor scroll model, shared split-diff scroll sync, and
//! strict `O(viewport)` row virtualization invariants.
//!
//! Combines Zed's `ScrollAnchor` / `SharedScrollAnchor` semantics (pinning the
//! visible logical line across edits above the viewport) with Winc's `f64`
//! vertical pixel coordinates (eliminating `f32` precision loss above `2^24 px`
//! on million-line files).

mod scrollbar;

pub use scrollbar::{
    DEFAULT_MIN_THUMB_PX, ScrollbarConfig, ScrollbarDragState, ScrollbarOrientation,
    ScrollbarThumb, TrackClickOutcome, compute_scrollbar_thumb, drag_pointer_to_scroll,
    track_click_to_scroll,
};

use kode_buffer::ByteOffset;

use crate::layout_map::DEFAULT_BOTTOM_OVERSCROLL_FRACTION;
use crate::view::{AnchorAffinity, AnchorEdit, ViewAnchor, remap_line_number, remap_offset};

/// Zed-style anchored scroll origin keeping the top visible logical line steady
/// when lines are inserted, deleted, or folded above the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollAnchor {
    /// Byte offset inside the document of the anchored line start.
    pub anchor_byte: ByteOffset,
    /// Zero-based visual/logical row index pinned to the top edge of the viewport.
    pub anchor_line: u64,
    /// Sub-line pixel offset (`[0.0, line_height_px)`) scrolled past `anchor_line`.
    pub sub_line_offset_px: f64,
    /// Horizontal scroll offset in logical pixels (`>= 0.0`).
    pub offset_x_px: f64,
    /// Affinity applied when an edit spans `anchor_byte`.
    pub affinity: AnchorAffinity,
}

impl ScrollAnchor {
    /// Creates an anchor pinned at the origin of row `0`.
    #[must_use]
    pub const fn origin() -> Self {
        Self {
            anchor_byte: ByteOffset::ZERO,
            anchor_line: 0,
            sub_line_offset_px: 0.0,
            offset_x_px: 0.0,
            affinity: AnchorAffinity::Start,
        }
    }

    /// Resolves this anchor to an absolute `f64` vertical pixel coordinate.
    ///
    /// Uses `f64` throughout so multi-million-line files (`> 2^24 px`) keep exact
    /// sub-pixel positioning without precision collapse.
    #[must_use]
    pub fn to_scroll_top_px(self, line_height_px: f64) -> f64 {
        let lh = sanitize_positive(line_height_px, 1.0);
        let sub = if self.sub_line_offset_px.is_finite() {
            self.sub_line_offset_px.clamp(0.0, lh)
        } else {
            0.0
        };
        (self.anchor_line as f64 * lh + sub).max(0.0)
    }

    /// Recomputes `anchor_line` and `sub_line_offset_px` from an absolute `f64` scroll coordinate.
    #[must_use]
    pub fn from_scroll_position(
        scroll_top_px: f64,
        scroll_left_px: f64,
        line_height_px: f64,
        anchor_byte: ByteOffset,
    ) -> Self {
        let lh = sanitize_positive(line_height_px, 1.0);
        let y = sanitize_non_negative(scroll_top_px);
        let x = sanitize_non_negative(scroll_left_px);
        let line_f = (y / lh).floor();
        let anchor_line = if line_f >= u64::MAX as f64 {
            u64::MAX
        } else {
            line_f as u64
        };
        let sub_line_offset_px = (y - anchor_line as f64 * lh).clamp(0.0, lh);
        Self {
            anchor_byte,
            anchor_line,
            sub_line_offset_px,
            offset_x_px: x,
            affinity: AnchorAffinity::Start,
        }
    }

    /// Remaps the anchored line and byte offset across one document edit.
    ///
    /// Edits strictly before `anchor_line` shift `anchor_line` by the signed line delta
    /// while preserving `sub_line_offset_px`, so visible text stays visually stationary.
    #[must_use]
    pub fn remap(
        self,
        edit: &AnchorEdit,
        edit_start_line: u64,
        edit_end_line: u64,
    ) -> Self {
        let anchor_byte = remap_offset(self.anchor_byte, edit, self.affinity);
        let anchor_line = remap_line_number(self.anchor_line, edit_start_line, edit_end_line, edit);
        let sub_line_offset_px =
            if edit_start_line <= self.anchor_line && self.anchor_line < edit_end_line {
                0.0
            } else {
                self.sub_line_offset_px
            };
        Self {
            anchor_byte,
            anchor_line,
            sub_line_offset_px,
            offset_x_px: self.offset_x_px,
            affinity: self.affinity,
        }
    }
}

/// Companion-aware scroll anchor used to synchronize split-diff panes without feedback loops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharedScrollAnchor {
    /// Latest committed scroll anchor written by the leading pane.
    pub anchor: ScrollAnchor,
    /// Opaque identifier of the display map that authored `anchor`.
    pub display_map_id: Option<u64>,
}

impl SharedScrollAnchor {
    /// Constructs a new shared scroll anchor tagged with `display_map_id`.
    #[must_use]
    pub const fn new(anchor: ScrollAnchor, display_map_id: Option<u64>) -> Self {
        Self {
            anchor,
            display_map_id,
        }
    }

    /// Returns `true` when `local_display_map_id` matches the pane that last wrote `anchor`.
    #[must_use]
    pub const fn is_native_for(self, local_display_map_id: u64) -> bool {
        match self.display_map_id {
            Some(id) => id == local_display_map_id,
            None => true,
        }
    }

    /// Resolves this shared anchor for `local_display_map_id`, mapping through `companion_to_local`
    /// only when the anchor originated on the companion pane.
    #[must_use]
    pub fn resolve_scroll_top_px(
        self,
        local_display_map_id: u64,
        line_height_px: f64,
        companion_to_local: impl FnOnce(u64) -> u64,
    ) -> f64 {
        let local_line = if self.is_native_for(local_display_map_id) {
            self.anchor.anchor_line
        } else {
            companion_to_local(self.anchor.anchor_line)
        };
        ScrollAnchor {
            anchor_line: local_line,
            ..self.anchor
        }
        .to_scroll_top_px(line_height_px)
    }
}

/// Document and viewport dimensions driving `f64` scroll bounds and virtualization.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMetrics {
    /// Total number of visual rows in the document (after folding and wrapping).
    pub total_rows: u64,
    /// Height of one visual row in logical pixels (`> 0.0`).
    pub line_height_px: f64,
    /// Visible viewport height in logical pixels (`>= 0.0`).
    pub viewport_height_px: f64,
    /// Widest visible or estimated line width in logical pixels (`>= 0.0`).
    pub max_line_width_px: f64,
    /// Visible viewport text width in logical pixels (`>= 0.0`).
    pub viewport_width_px: f64,
    /// Fraction of viewport height allowed as bottom overscroll (`[0.0, 0.9]`).
    pub overscroll_fraction: f64,
}

impl Default for ScrollMetrics {
    fn default() -> Self {
        Self {
            total_rows: 1,
            line_height_px: 20.0,
            viewport_height_px: 600.0,
            max_line_width_px: 0.0,
            viewport_width_px: 800.0,
            overscroll_fraction: f64::from(DEFAULT_BOTTOM_OVERSCROLL_FRACTION),
        }
    }
}

impl ScrollMetrics {
    /// Total scrollable content height in `f64` pixels including bottom overscroll.
    #[must_use]
    pub fn total_content_height_px(self) -> f64 {
        let lh = sanitize_positive(self.line_height_px, 1.0);
        let raw_h = self.total_rows as f64 * lh;
        if self.total_rows <= 1 {
            return raw_h;
        }
        let vh = sanitize_non_negative(self.viewport_height_px);
        let frac = if self.overscroll_fraction.is_finite() {
            self.overscroll_fraction.clamp(0.0, 0.9)
        } else {
            0.0
        };
        let overscroll = (vh * frac).min((self.total_rows - 1) as f64 * lh);
        raw_h + overscroll
    }

    /// Maximum legal vertical scroll offset in `f64` pixels.
    ///
    /// Guarantees the last line can never scroll completely out of view while
    /// allowing `overscroll_fraction` breathing room below EOF.
    #[must_use]
    pub fn max_scroll_top_px(self) -> f64 {
        if self.total_rows <= 1 {
            return 0.0;
        }
        let lh = sanitize_positive(self.line_height_px, 1.0);
        let vh = sanitize_non_negative(self.viewport_height_px);
        let frac = if self.overscroll_fraction.is_finite() {
            self.overscroll_fraction.clamp(0.0, 0.9)
        } else {
            0.0
        };
        let content_h = self.total_rows as f64 * lh;
        let overscroll = vh * frac;
        (content_h - vh + overscroll)
            .min((self.total_rows - 1) as f64 * lh)
            .max(0.0)
    }

    /// Maximum legal horizontal scroll offset in `f64` pixels.
    #[must_use]
    pub fn max_scroll_left_px(self) -> f64 {
        let content_w = sanitize_non_negative(self.max_line_width_px);
        let vw = sanitize_non_negative(self.viewport_width_px);
        (content_w - vw).max(0.0)
    }

    /// Clamps a candidate vertical scroll offset into `[0.0, max_scroll_top_px()]`.
    #[must_use]
    pub fn clamp_vertical(self, y_px: f64) -> f64 {
        sanitize_non_negative(y_px).min(self.max_scroll_top_px())
    }

    /// Clamps a candidate horizontal scroll offset into `[0.0, max_scroll_left_px()]`.
    #[must_use]
    pub fn clamp_horizontal(self, x_px: f64) -> f64 {
        sanitize_non_negative(x_px).min(self.max_scroll_left_px())
    }
}

/// Strictly bounded visible row range emitted by `O(viewport)` virtualization.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportWindow {
    /// Inclusive first visual row intersecting the viewport.
    pub first_row: u64,
    /// Exclusive end row index clamped to `metrics.total_rows`.
    pub end_row_exclusive: u64,
    /// Sub-line pixel shift (`[0.0, line_height_px)`) for smooth scrolling.
    pub sub_line_offset_px: f64,
    /// Clamped vertical scroll offset backing this window.
    pub scroll_top_px: f64,
    /// Exact number of rows to materialize (`end_row_exclusive - first_row`).
    pub visible_row_count: usize,
}

/// Computes the exact bounded row slice visible at `scroll_top_px` for any file size.
#[must_use]
pub fn compute_viewport_window(scroll_top_px: f64, metrics: ScrollMetrics) -> ViewportWindow {
    if metrics.total_rows == 0 {
        return ViewportWindow {
            first_row: 0,
            end_row_exclusive: 0,
            sub_line_offset_px: 0.0,
            scroll_top_px: 0.0,
            visible_row_count: 0,
        };
    }
    let lh = sanitize_positive(metrics.line_height_px, 1.0);
    let vh = sanitize_non_negative(metrics.viewport_height_px);
    let clamped_y = metrics.clamp_vertical(scroll_top_px);
    let first_f = (clamped_y / lh).floor();
    let first_row = if first_f >= metrics.total_rows as f64 {
        metrics.total_rows - 1
    } else {
        first_f as u64
    };
    let sub_line_offset_px = (clamped_y - first_row as f64 * lh).clamp(0.0, lh);
    let needed_rows = ((vh + sub_line_offset_px) / lh).ceil().max(1.0) as u64;
    let end_row_exclusive = first_row
        .saturating_add(needed_rows)
        .min(metrics.total_rows);
    let visible_row_count = end_row_exclusive
        .saturating_sub(first_row)
        .min(usize::MAX as u64) as usize;
    ViewportWindow {
        first_row,
        end_row_exclusive,
        sub_line_offset_px,
        scroll_top_px: clamped_y,
        visible_row_count,
    }
}

/// Stateful `f64` scroll controller pairing a pinned `ScrollAnchor` with clamped pixel offsets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollController {
    anchor: ScrollAnchor,
    scroll_top_px: f64,
    scroll_left_px: f64,
    metrics: ScrollMetrics,
}

impl ScrollController {
    /// Creates a scroll controller starting at document origin.
    #[must_use]
    pub fn new(metrics: ScrollMetrics) -> Self {
        Self {
            anchor: ScrollAnchor::origin(),
            scroll_top_px: 0.0,
            scroll_left_px: 0.0,
            metrics,
        }
    }

    /// Returns the active pinned `ScrollAnchor`.
    #[must_use]
    pub const fn anchor(&self) -> ScrollAnchor {
        self.anchor
    }

    /// Returns the current clamped `f64` vertical scroll offset.
    #[must_use]
    pub const fn scroll_top_px(&self) -> f64 {
        self.scroll_top_px
    }

    /// Returns the current clamped `f64` horizontal scroll offset.
    #[must_use]
    pub const fn scroll_left_px(&self) -> f64 {
        self.scroll_left_px
    }

    /// Returns the current `ScrollMetrics`.
    #[must_use]
    pub const fn metrics(&self) -> ScrollMetrics {
        self.metrics
    }

    /// Replaces `metrics` (e.g., on window resize or zoom) while keeping the anchored row pinned.
    pub fn set_metrics(&mut self, metrics: ScrollMetrics) {
        self.metrics = metrics;
        let resolved_y = self.anchor.to_scroll_top_px(self.metrics.line_height_px);
        self.scroll_top_px = self.metrics.clamp_vertical(resolved_y);
        self.scroll_left_px = self.metrics.clamp_horizontal(self.scroll_left_px);
        self.anchor = ScrollAnchor::from_scroll_position(
            self.scroll_top_px,
            self.scroll_left_px,
            self.metrics.line_height_px,
            self.anchor.anchor_byte,
        );
    }

    /// Scrolls smoothly by `(dx_px, dy_px)` (wheel / precision touchpad deltas) and updates `anchor`.
    pub fn scroll_by(&mut self, dx_px: f64, dy_px: f64) {
        let next_x = self.scroll_left_px + sanitize_finite(dx_px);
        let next_y = self.scroll_top_px + sanitize_finite(dy_px);
        self.set_position(next_x, next_y, self.anchor.anchor_byte);
    }

    /// Jumps vertically to `y_px` (clamped to legal bounds) and pins the new top row anchor.
    pub fn scroll_to_top_px(&mut self, y_px: f64) {
        self.set_position(self.scroll_left_px, y_px, self.anchor.anchor_byte);
    }

    /// Jumps horizontally to `x_px` (clamped to legal bounds).
    pub fn scroll_to_left_px(&mut self, x_px: f64) {
        self.set_position(x_px, self.scroll_top_px, self.anchor.anchor_byte);
    }

    /// Scrolls up by one viewport page, preserving `overlap_rows` lines of context.
    pub fn page_up(&mut self, overlap_rows: u64) {
        let step = self.page_step_px(overlap_rows);
        self.scroll_by(0.0, -step);
    }

    /// Scrolls down by one viewport page, preserving `overlap_rows` lines of context.
    pub fn page_down(&mut self, overlap_rows: u64) {
        let step = self.page_step_px(overlap_rows);
        self.scroll_by(0.0, step);
    }

    /// Scrolls minimally so `line` (with `margin_rows` padding) is completely visible.
    pub fn ensure_line_visible(&mut self, line: u64, margin_rows: u64) {
        if self.metrics.total_rows == 0 {
            return;
        }
        let lh = sanitize_positive(self.metrics.line_height_px, 1.0);
        let vh = sanitize_non_negative(self.metrics.viewport_height_px);
        let target = line.min(self.metrics.total_rows - 1);
        let margin_px = margin_rows as f64 * lh;
        let line_top = target as f64 * lh;
        let line_bottom = line_top + lh;
        let view_top = self.scroll_top_px;
        let view_bottom = view_top + vh;
        if line_top - margin_px < view_top {
            self.scroll_to_top_px(line_top - margin_px);
        } else if line_bottom + margin_px > view_bottom {
            self.scroll_to_top_px(line_bottom + margin_px - vh);
        }
    }

    /// Remaps `anchor` across a document edit so edits above the viewport keep visible text steady.
    pub fn apply_edit(&mut self, edit: &AnchorEdit, edit_start_line: u64, edit_end_line: u64) {
        let delta = edit.line_delta();
        let next_rows = i128::from(self.metrics.total_rows)
            .saturating_add(delta)
            .clamp(1, i128::from(u64::MAX)) as u64;
        self.metrics.total_rows = next_rows;
        self.anchor = self.anchor.remap(edit, edit_start_line, edit_end_line);
        let resolved_y = self.anchor.to_scroll_top_px(self.metrics.line_height_px);
        self.scroll_top_px = self.metrics.clamp_vertical(resolved_y);
        self.anchor.sub_line_offset_px =
            (self.scroll_top_px - self.anchor.anchor_line as f64 * sanitize_positive(self.metrics.line_height_px, 1.0))
                .clamp(0.0, sanitize_positive(self.metrics.line_height_px, 1.0));
    }

    /// Returns the strictly bounded `ViewportWindow` for the current scroll state.
    #[must_use]
    pub fn viewport_window(&self) -> ViewportWindow {
        compute_viewport_window(self.scroll_top_px, self.metrics)
    }

    /// Projects the current scroll state into `kode_editor::view::ViewAnchor`.
    #[must_use]
    pub fn to_view_anchor(&self, caret: ByteOffset) -> ViewAnchor {
        ViewAnchor {
            caret,
            scroll_top_px: self.scroll_top_px,
            horizontal_scroll_px: self.scroll_left_px,
            viewport_line: self.anchor.anchor_line,
        }
    }

    fn set_position(&mut self, x_px: f64, y_px: f64, anchor_byte: ByteOffset) {
        self.scroll_left_px = self.metrics.clamp_horizontal(x_px);
        self.scroll_top_px = self.metrics.clamp_vertical(y_px);
        self.anchor = ScrollAnchor::from_scroll_position(
            self.scroll_top_px,
            self.scroll_left_px,
            self.metrics.line_height_px,
            anchor_byte,
        );
    }

    fn page_step_px(&self, overlap_rows: u64) -> f64 {
        let lh = sanitize_positive(self.metrics.line_height_px, 1.0);
        let vh = sanitize_non_negative(self.metrics.viewport_height_px);
        (vh - overlap_rows as f64 * lh).max(lh)
    }
}

fn sanitize_finite(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

fn sanitize_non_negative(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn sanitize_positive(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests;
