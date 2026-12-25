// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for `f64` large-file scroll precision, `ScrollAnchor` pin stability,
//! `SharedScrollAnchor` sync, `O(viewport)` virtualization, and scrollbar drag math.

use kode_buffer::ByteOffset;

use super::{
    DEFAULT_MIN_THUMB_PX, ScrollAnchor, ScrollController, ScrollMetrics, ScrollbarConfig,
    ScrollbarDragState, SharedScrollAnchor, TrackClickOutcome, compute_scrollbar_thumb,
    compute_viewport_window, drag_pointer_to_scroll, track_click_to_scroll,
};
use crate::view::AnchorEdit;

#[test]
fn f64_scroll_preserves_subpixel_precision_above_f32_limit() {
    // 2,000,000 lines * 20 px = 40,000,000 px (> 2^24 where f32 loses 1px steps).
    let metrics = ScrollMetrics {
        total_rows: 2_000_000,
        line_height_px: 20.0,
        viewport_height_px: 800.0,
        max_line_width_px: 2_400.0,
        viewport_width_px: 900.0,
        overscroll_fraction: 0.40,
    };
    let mut ctrl = ScrollController::new(metrics);
    let deep_y = 33_554_432.5_f64;
    ctrl.scroll_to_top_px(deep_y);
    assert!((ctrl.scroll_top_px() - deep_y).abs() < 1e-6);
    assert_eq!(ctrl.anchor().anchor_line, 1_677_721);
    assert!((ctrl.anchor().sub_line_offset_px - 12.5).abs() < 1e-6);

    ctrl.scroll_by(125.25, 0.75);
    assert!((ctrl.scroll_top_px() - (deep_y + 0.75)).abs() < 1e-6);
    assert!((ctrl.scroll_left_px() - 125.25).abs() < 1e-6);

    // Non-finite inputs must never poison scroll offsets.
    ctrl.scroll_by(f64::NAN, f64::INFINITY);
    assert!((ctrl.scroll_top_px() - (deep_y + 0.75)).abs() < 1e-6);
    assert!((ctrl.scroll_left_px() - 125.25).abs() < 1e-6);
}

#[test]
fn scroll_anchor_pins_visible_line_across_edits_above_and_below() {
    let metrics = ScrollMetrics {
        total_rows: 500,
        line_height_px: 20.0,
        viewport_height_px: 400.0,
        ..ScrollMetrics::default()
    };
    let mut ctrl = ScrollController::new(metrics);
    ctrl.scroll_to_top_px(200.0 + 7.5); // row 10, +7.5px sub-line offset.
    assert_eq!(ctrl.anchor().anchor_line, 10);

    // Insert 5 lines above the viewport -> anchor shifts from row 10 to 15, sub-line kept.
    let above = AnchorEdit::insertion(ByteOffset(10), 120, 5);
    ctrl.apply_edit(&above, 2, 2);
    assert_eq!(ctrl.metrics().total_rows, 505);
    assert_eq!(ctrl.anchor().anchor_line, 15);
    assert!((ctrl.anchor().sub_line_offset_px - 7.5).abs() < 1e-6);
    assert!((ctrl.scroll_top_px() - 307.5).abs() < 1e-6);

    // Insert 3 lines strictly below the viewport -> anchor stays on row 15.
    let below = AnchorEdit::insertion(ByteOffset(2_000), 60, 3);
    ctrl.apply_edit(&below, 40, 40);
    assert_eq!(ctrl.anchor().anchor_line, 15);
    assert!((ctrl.scroll_top_px() - 307.5).abs() < 1e-6);

    // Edit spanning the anchored line collapses cleanly to edit_start_line with zero sub-offset.
    let spanning = AnchorEdit::deletion(ByteOffset(50), ByteOffset(180), 4);
    ctrl.apply_edit(&spanning, 14, 18);
    assert_eq!(ctrl.anchor().anchor_line, 14);
    assert_eq!(ctrl.anchor().sub_line_offset_px, 0.0);
}

#[test]
fn shared_scroll_anchor_syncs_split_diff_panes_without_cross_talk() {
    let leader_anchor = ScrollAnchor::from_scroll_position(245.0, 0.0, 20.0, ByteOffset(420));
    let shared = SharedScrollAnchor::new(leader_anchor, Some(101));
    assert!(shared.is_native_for(101));
    assert!(!shared.is_native_for(202));

    let local_y = shared.resolve_scroll_top_px(101, 20.0, |_| 999);
    assert!((local_y - 245.0).abs() < 1e-6);

    // Companion display map shifts row 12 to row 18 while keeping the 5px sub-line offset.
    let companion_y = shared.resolve_scroll_top_px(202, 20.0, |row| row + 6);
    assert!((companion_y - 365.0).abs() < 1e-6);
}

#[test]
fn viewport_window_stays_strictly_bounded_for_100k_and_10m_line_files() {
    for total_rows in [100_000_u64, 10_000_000_u64] {
        let metrics = ScrollMetrics {
            total_rows,
            line_height_px: 20.0,
            viewport_height_px: 600.0,
            overscroll_fraction: 0.40,
            ..ScrollMetrics::default()
        };
        let max_y = metrics.max_scroll_top_px();
        // 40% overscroll allows scrolling past (total - viewport) by 240 px.
        let expected_max = total_rows as f64 * 20.0 - 600.0 + 240.0;
        assert!((max_y - expected_max).abs() < 1e-6);

        let mid = compute_viewport_window(total_rows as f64 * 10.0 + 13.0, metrics);
        assert!(mid.visible_row_count <= 32);
        assert!((mid.sub_line_offset_px - 13.0).abs() < 1e-6);
        assert!(mid.end_row_exclusive <= total_rows);

        let end = compute_viewport_window(max_y + 10_000.0, metrics);
        assert!((end.scroll_top_px - max_y).abs() < 1e-6);
        assert_eq!(end.end_row_exclusive, total_rows);
        assert!(end.visible_row_count <= 32);
    }
}

#[test]
fn page_navigation_and_caret_follow_respect_overlap_and_margins() {
    let metrics = ScrollMetrics {
        total_rows: 100,
        line_height_px: 20.0,
        viewport_height_px: 200.0,
        overscroll_fraction: 0.0,
        ..ScrollMetrics::default()
    };
    let mut ctrl = ScrollController::new(metrics);
    ctrl.page_down(2); // step = 200 - 40 = 160 px.
    assert!((ctrl.scroll_top_px() - 160.0).abs() < 1e-6);
    ctrl.page_up(2);
    assert!((ctrl.scroll_top_px() - 0.0).abs() < 1e-6);

    // Ensure line 50 is visible with 2-line bottom margin -> bottom at 53 * 20 = 1060 -> top 860.
    ctrl.ensure_line_visible(50, 2);
    assert!((ctrl.scroll_top_px() - 860.0).abs() < 1e-6);
    // Ensure line 5 visible with 2-line top margin -> 3 * 20 = 60.
    ctrl.ensure_line_visible(5, 2);
    assert!((ctrl.scroll_top_px() - 60.0).abs() < 1e-6);
    let view = ctrl.to_view_anchor(ByteOffset(80));
    assert_eq!(view.viewport_line, 3);
    assert_eq!(view.caret, ByteOffset(80));
}

#[test]
fn scrollbar_thumb_clamps_minimum_size_preserves_grab_offset_and_pages_track() {
    // Hidden when content fits inside viewport.
    assert!(compute_scrollbar_thumb(0.0, 400.0, 600.0, 0.0, 600.0, ScrollbarConfig::default()).is_none());

    // Enforces min_thumb_px = 24.0 on a 10M-line file.
    let content_h = 200_000_000.0;
    let max_scroll = content_h - 600.0;
    let thumb = compute_scrollbar_thumb(
        max_scroll * 0.25,
        content_h,
        600.0,
        max_scroll,
        600.0,
        ScrollbarConfig::default(),
    )
    .unwrap_or_else(|| panic!("expected visible thumb"));
    assert!((thumb.thumb_len_px - DEFAULT_MIN_THUMB_PX).abs() < 1e-6);
    assert!((thumb.thumb_offset_px - 0.25 * 576.0).abs() < 1e-6);

    // Dragging from a grab point 9px inside the thumb preserves that grab point exactly.
    let grab = ScrollbarDragState::begin(thumb.thumb_offset_px + 9.0, thumb, max_scroll * 0.25);
    let dragged_scroll = drag_pointer_to_scroll(0.75 * 576.0 + 9.0, thumb, grab);
    assert!((dragged_scroll - max_scroll * 0.75).abs() < 1e-3);

    // Track clicks distinguish before, on, and after the thumb.
    assert_eq!(
        track_click_to_scroll(thumb.thumb_offset_px + 5.0, max_scroll * 0.25, 600.0, thumb),
        TrackClickOutcome::OnThumb
    );
    assert!(matches!(
        track_click_to_scroll(thumb.thumb_offset_px - 10.0, 1_000.0, 600.0, thumb),
        TrackClickOutcome::PageBack(v) if (v - 400.0).abs() < 1e-6
    ));
    assert!(matches!(
        track_click_to_scroll(thumb.thumb_offset_px + thumb.thumb_len_px + 10.0, 1_000.0, 600.0, thumb),
        TrackClickOutcome::PageForward(v) if (v - 1_600.0).abs() < 1e-6
    ));
}
