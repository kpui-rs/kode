// @author kongweiguang
#![deny(unsafe_code)]

//! Right-edge overview markers for diagnostics, search hits, Git changes, and the caret.
//!
//! Markers reuse the editor overlay scrollbar track and stay bounded to 64 nodes so a
//! million-line file with dense diagnostics can never inflate the frame plan.

use super::super::common::RenderContext;
use super::super::scrollbar::ScrollMarker;

/// Upper bound on emitted overview markers per frame.
pub(crate) const MAX_OVERVIEW_MARKERS: usize = 64;

/// Maps a 1-based document line to a quantized Y offset on the scrollbar track.
#[must_use]
pub(crate) fn marker_top_px(line: u64, total_lines: usize, track_height_px: f32) -> f32 {
    if line == 0 || total_lines == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return 0.0;
    }
    let ratio = ((line.saturating_sub(1) as f32) / total_lines.max(1) as f32).clamp(0.0, 1.0);
    (ratio * (track_height_px - 2.0).max(0.0)).round()
}

/// Collects deduplicated overview markers for the active document.
#[must_use]
pub(crate) fn collect(
    context: &RenderContext<'_>,
    total_lines: usize,
    track_height_px: f32,
) -> Vec<ScrollMarker> {
    if total_lines == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return Vec::new();
    }
    let styles = &context.styles.scrollbar;
    let mut markers: Vec<ScrollMarker> = Vec::with_capacity(MAX_OVERVIEW_MARKERS);
    let mut push = |line: u64, style: kpui::prelude::StyleId| {
        if line == 0 || markers.len() >= MAX_OVERVIEW_MARKERS {
            return;
        }
        let top_px = marker_top_px(line, total_lines, track_height_px);
        if markers
            .iter()
            .any(|marker| marker.top_px == top_px && marker.style == style)
        {
            return;
        }
        markers.push(ScrollMarker {
            top_px,
            style,
            action: Some(context.routes.jump_to_line.bind(line)),
        });
    };
    for diagnostic in &context.view.problems_current {
        push(
            diagnostic.line,
            if diagnostic.is_error {
                styles.marker_error
            } else {
                styles.marker_warning
            },
        );
    }
    for &line in &context.shell.w6.find_replace.match_lines {
        push(line, styles.marker_search);
    }
    if let Some(snapshot) = super::gutter_diff::active_git_gutter(context) {
        for (line, _status) in snapshot.lines_with_status() {
            push(line, styles.marker_git);
        }
    }
    push(context.view.cursor_line, styles.marker_caret);
    markers.sort_by(|a, b| a.top_px.total_cmp(&b.top_px));
    markers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_positions_are_monotonic_and_bounded() {
        let y0 = marker_top_px(1, 100, 202.0);
        let y1 = marker_top_px(51, 100, 202.0);
        let y2 = marker_top_px(100, 100, 202.0);
        assert_eq!(y0, 0.0);
        assert!(y0 < y1 && y1 < y2);
        assert!(y2 <= 200.0);
        assert_eq!(marker_top_px(0, 100, 202.0), 0.0);
        assert_eq!(marker_top_px(10, 0, 202.0), 0.0);
        assert_eq!(marker_top_px(10, 100, f32::NAN), 0.0);
    }
}
