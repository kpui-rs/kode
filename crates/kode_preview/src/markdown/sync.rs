// @author kongweiguang

//! Bidirectional `SplitScroll` interpolation with bottom alignment and quantized ping-pong latch.

use super::rich::{PreviewSyncAnchor, interpolate_preview_y, interpolate_source_line};

/// Inline parse budget matching one quarter of a 60 Hz frame (`4 ms`).
pub const INLINE_PARSE_BUDGET_MS: u64 = 4;
/// Coalesced debounce delay for expensive documents exceeding the inline budget (`80 ms`).
pub const COALESCE_DEBOUNCE_MS: u64 = 80;

/// Quantized latch key preventing bidirectional scroll updates from re-triggering each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncLatch {
    /// Logical document identifier (for example `ViewId::raw()`).
    pub doc_id: u64,
    /// Quantized source line (`source_line * 16.0` rounded).
    pub source_line_q: i64,
    /// Quantized preview maximum scroll extent in logical pixels.
    pub max_scroll_q: i64,
}

impl SyncLatch {
    /// Quantizes continuous scroll metrics so sub-pixel rounding never causes ping-pong loops.
    #[must_use]
    pub fn from_state(doc_id: u64, source_line: f64, preview_max_scroll_px: f32) -> Self {
        let safe_line = if source_line.is_finite() {
            source_line.max(0.0)
        } else {
            0.0
        };
        let safe_max = if preview_max_scroll_px.is_finite() {
            preview_max_scroll_px.max(0.0)
        } else {
            0.0
        };
        Self {
            doc_id,
            source_line_q: (safe_line * 16.0).round() as i64,
            max_scroll_q: (safe_max * 2.0).round() as i64,
        }
    }
}

/// Bidirectional Markdown split-scroll mapper with last-screen bottom alignment.
///
/// Mirrors the proven anchor-based `SplitScroll` model: piecewise-linear interpolation over
/// monotonic `(source_line, preview_y)` anchors covers the document body, and any surplus
/// preview height beyond the last anchor is proportionally distributed across the final screen
/// so both panes reach the bottom simultaneously.
#[derive(Clone, Copy, Debug)]
pub struct SplitScroll<'a> {
    anchors: &'a [PreviewSyncAnchor],
    source_max_line: f64,
    source_screen_lines: f64,
    preview_max_scroll_px: f32,
    tail_surplus_px: f32,
}

impl<'a> SplitScroll<'a> {
    /// Constructs a bidirectional mapper from anchors and live pane scroll extents.
    #[must_use]
    pub fn new(
        anchors: &'a [PreviewSyncAnchor],
        source_max_line: f64,
        source_screen_lines: f64,
        preview_max_scroll_px: f32,
    ) -> Self {
        let max_line = if source_max_line.is_finite() {
            source_max_line.max(0.0)
        } else {
            0.0
        };
        let screen = if source_screen_lines.is_finite() {
            source_screen_lines.max(0.0).min(max_line)
        } else {
            0.0
        };
        let max_preview = if preview_max_scroll_px.is_finite() {
            preview_max_scroll_px.max(0.0)
        } else {
            0.0
        };
        let tail_anchor_y = interpolate_preview_y_f64(anchors, max_line.max(1.0));
        let tail_surplus_px = (max_preview - tail_anchor_y).max(0.0);
        Self {
            anchors,
            source_max_line: max_line,
            source_screen_lines: screen,
            preview_max_scroll_px: max_preview,
            tail_surplus_px,
        }
    }

    /// Maps a 0-based or 1-based fractional source line to preview scroll Y pixels.
    #[must_use]
    pub fn preview_y_for_source_line(&self, source_line: f64) -> f32 {
        if !source_line.is_finite() || self.preview_max_scroll_px <= 0.0 {
            return 0.0;
        }
        let row = source_line.clamp(0.0, self.source_max_line);
        if self.source_max_line > 0.0 && row >= self.source_max_line {
            return self.preview_max_scroll_px;
        }
        let base_y = interpolate_preview_y_f64(self.anchors, row.max(1.0));
        let share = if self.source_screen_lines > 0.0 && self.tail_surplus_px > 0.0 {
            ((row - (self.source_max_line - self.source_screen_lines)) / self.source_screen_lines)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        (base_y + self.tail_surplus_px * share as f32).clamp(0.0, self.preview_max_scroll_px)
    }

    /// Maps a preview scroll Y pixel offset back to a fractional source line.
    #[must_use]
    pub fn source_line_for_preview_y(&self, preview_y: f32) -> f64 {
        if !preview_y.is_finite() || preview_y <= 0.0 || self.source_max_line <= 0.0 {
            return 0.0;
        }
        let y = preview_y.clamp(0.0, self.preview_max_scroll_px);
        if self.preview_max_scroll_px > 0.0 && y >= self.preview_max_scroll_px {
            return self.source_max_line;
        }
        let base_line = (interpolate_source_line(self.anchors, y) as f64)
            .clamp(0.0, self.source_max_line);
        let tail_start = (self.source_max_line - self.source_screen_lines).max(0.0);
        if self.tail_surplus_px <= 0.0 || base_line <= tail_start {
            return base_line;
        }
        // Invert the last-screen blend with binary search so both endpoints align smoothly.
        let (mut lo, mut hi) = (tail_start, base_line);
        for _ in 0..f32::MANTISSA_DIGITS {
            let mid = (lo + hi) * 0.5;
            if self.preview_y_for_source_line(mid) < y {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        hi
    }
}

/// Adaptive parse scheduler choosing inline `4 ms` re-parse vs `80 ms` coalesced refresh.
#[derive(Clone, Copy, Debug, Default)]
pub struct AdaptiveParseBudget {
    last_parse_ms: u64,
    dirty_since_ms: Option<u64>,
}

impl AdaptiveParseBudget {
    /// Records the wall-clock duration of the latest Markdown parse pass.
    pub fn record_parse_ms(&mut self, elapsed_ms: u64) {
        self.last_parse_ms = elapsed_ms;
        self.dirty_since_ms = None;
    }

    /// Marks the active Markdown buffer dirty at `now_ms` and returns whether to parse right now.
    pub fn should_parse_now(&mut self, now_ms: u64) -> bool {
        if self.last_parse_ms <= INLINE_PARSE_BUDGET_MS {
            self.dirty_since_ms = None;
            return true;
        }
        let started = *self.dirty_since_ms.get_or_insert(now_ms);
        if now_ms.saturating_sub(started) >= COALESCE_DEBOUNCE_MS {
            self.dirty_since_ms = None;
            true
        } else {
            false
        }
    }

    /// Returns `true` when an edit is still waiting for its coalesced debounce deadline.
    #[must_use]
    pub const fn has_pending(&self) -> bool {
        self.dirty_since_ms.is_some()
    }
}

fn interpolate_preview_y_f64(anchors: &[PreviewSyncAnchor], source_line: f64) -> f32 {
    let Some(first) = anchors.first() else {
        return 0.0;
    };
    if !source_line.is_finite() || source_line <= first.source_line as f64 || anchors.len() == 1 {
        return interpolate_preview_y(anchors, first.source_line);
    }
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if source_line <= b.source_line as f64 {
            let span = (b.source_line.saturating_sub(a.source_line)).max(1) as f64;
            let t = ((source_line - a.source_line as f64) / span).clamp(0.0, 1.0);
            return a.preview_y + (b.preview_y - a.preview_y) * t as f32;
        }
    }
    anchors.last().map_or(0.0, |a| a.preview_y)
}
