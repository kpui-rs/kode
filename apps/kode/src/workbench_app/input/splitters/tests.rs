// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for splitter hit testing, drag clamping, capture transitions, and overrides.

use super::*;
use crate::workbench_app::geometry::PANEL_GAP;

fn desktop_metrics(prefs: PersistedLayoutPrefs) -> SplitterLayoutMetrics {
    SplitterLayoutMetrics {
        viewport_width: 1440.0,
        viewport_height: 900.0,
        drawer_mode: DrawerMode::Split,
        diff_toolbar_active: false,
        left_open: true,
        right_open: true,
        git_panel_active: true,
        git_refs_visible: true,
        git_details_visible: true,
        prefs,
    }
}

#[test]
fn hit_test_and_active_cursor_match_visible_splitters() {
    let prefs = PersistedLayoutPrefs::default();
    let metrics = desktop_metrics(prefs);
    let mut state = SplitterDragState::new();

    for id in SplitterId::ALL {
        let rect = metrics
            .splitter_rect(id)
            .unwrap_or_else(|| panic!("expected rect for {id:?}"));
        let center = Point::new(
            Px(rect.origin.x.0 + rect.size.width.0 * 0.5),
            Px(rect.origin.y.0 + rect.size.height.0 * 0.5),
        );
        assert_eq!(SplitterDragState::hit_test(center, &metrics), Some(id));
        assert_eq!(state.active_cursor(center, &metrics), Some(id.cursor()));
    }

    // Center editor interior does not hit any splitter.
    let editor_mid = Point::new(Px(720.0), Px(300.0));
    assert_eq!(SplitterDragState::hit_test(editor_mid, &metrics), None);
    assert_eq!(state.active_cursor(editor_mid, &metrics), None);

    // While dragging, cursor stays locked to the active splitter even off-handle.
    let _ = state.begin_drag(SplitterId::BottomDrawer, editor_mid, prefs);
    assert_eq!(
        state.active_cursor(editor_mid, &metrics),
        Some(CursorIcon::NsResize)
    );
    assert_eq!(state.cancel_drag(), CaptureRequest::Release);
    assert_eq!(state.active_cursor(editor_mid, &metrics), None);
}

#[test]
fn drag_clamps_keep_center_editor_and_bottom_drawer_usable() {
    let prefs = PersistedLayoutPrefs::default();
    let viewport = Size::new(Px(1000.0), Px(700.0));
    let mut state = SplitterDragState::new();

    // Drag left dock aggressively right; clamped to MAX_LEFT_DOCK_WIDTH_PX and center >= 240px.
    assert_eq!(
        state.begin_drag(
            SplitterId::LeftDock,
            Point::new(Px(300.0), Px(200.0)),
            prefs
        ),
        CaptureRequest::Start
    );
    let updated = state
        .update_drag(Point::new(Px(950.0), Px(200.0)), viewport, &prefs)
        .unwrap_or_else(|| panic!("expected clamped left dock update"));
    assert_eq!(updated.left_dock_width_px, MAX_LEFT_DOCK_WIDTH_PX);
    let body = viewport.width.0 - 2.0 * STRIPE_WIDTH_PX;
    assert!(body - updated.left_dock_width_px - DOCK_SPLITTER_GAP_PX >= MIN_CENTER_EDITOR_WIDTH_PX);
    let (cap, committed) = state.end_drag();
    assert_eq!(cap, CaptureRequest::Release);
    assert_eq!(committed, Some(updated));

    // Drag bottom drawer down past floor; clamps cleanly at 120px.
    let _ = state.begin_drag(
        SplitterId::BottomDrawer,
        Point::new(Px(500.0), Px(450.0)),
        prefs,
    );
    let bottom_updated = state
        .update_drag(Point::new(Px(500.0), Px(900.0)), viewport, &prefs)
        .unwrap_or_else(|| panic!("expected bottom drawer update"));
    assert_eq!(
        bottom_updated.bottom_drawer_height_px,
        MIN_BOTTOM_DRAWER_HEIGHT_PX
    );
    assert_eq!(state.cancel_drag(), CaptureRequest::Release);
    assert_eq!(state.active_drag(), None);
}

#[test]
fn right_and_git_splitters_invert_drag_direction_properly() {
    let prefs = PersistedLayoutPrefs::default();
    let viewport = Size::new(Px(1440.0), Px(900.0));
    let mut state = SplitterDragState::new();

    // Dragging right dock splitter left widens right dock.
    let _ = state.begin_drag(
        SplitterId::RightDock,
        Point::new(Px(1100.0), Px(300.0)),
        prefs,
    );
    let widened = state
        .update_drag(Point::new(Px(1040.0), Px(300.0)), viewport, &prefs)
        .unwrap_or_else(|| panic!("expected widened right dock"));
    assert_eq!(
        widened.right_dock_width_px,
        prefs.right_dock_width_px + 60.0
    );
    let _ = state.end_drag();

    // Dragging Git details splitter left widens details pane.
    let _ = state.begin_drag(
        SplitterId::GitDetails,
        Point::new(Px(1100.0), Px(700.0)),
        prefs,
    );
    let git_widened = state
        .update_drag(Point::new(Px(1060.0), Px(700.0)), viewport, &prefs)
        .unwrap_or_else(|| panic!("expected widened git details"));
    assert_eq!(
        git_widened.git_details_width_px,
        prefs.git_details_width_px + 40.0
    );
    let _ = state.end_drag();
}

#[test]
fn end_drag_without_movement_returns_no_persist_payload() {
    let prefs = PersistedLayoutPrefs::default();
    let mut state = SplitterDragState::new();
    assert_eq!(state.end_drag(), (CaptureRequest::Keep, None));
    assert_eq!(state.cancel_drag(), CaptureRequest::Keep);

    let _ = state.begin_drag(SplitterId::GitRefs, Point::new(Px(200.0), Px(700.0)), prefs);
    assert_eq!(state.end_drag(), (CaptureRequest::Release, None));
}

#[test]
fn layout_override_helpers_validate_finite_non_negative_dimensions() {
    let w =
        layout_override_fixed_w(264.0).unwrap_or_else(|| panic!("valid width override expected"));
    assert!(w.has_fixed_w());
    assert!(!w.has_fixed_h());
    assert_eq!(w.width_px(), 264.0);

    let h =
        layout_override_fixed_h(224.0).unwrap_or_else(|| panic!("valid height override expected"));
    assert!(h.has_fixed_h());
    assert!(!h.has_fixed_w());
    assert_eq!(h.height_px(), 224.0);

    assert!(layout_override_fixed_w(f32::NAN).is_none());
    assert!(layout_override_fixed_w(-1.0).is_none());
    assert!(layout_override_fixed_h(f32::INFINITY).is_none());
    assert!(layout_override_fixed_h(-0.5).is_none());
}

#[test]
fn narrow_window_hides_side_dock_splitters_and_git_splitters_skip_header() {
    let prefs = PersistedLayoutPrefs::default();
    let mut narrow = desktop_metrics(prefs);
    narrow.viewport_width = 480.0;
    assert_eq!(narrow.splitter_rect(SplitterId::LeftDock), None);
    assert_eq!(narrow.splitter_rect(SplitterId::RightDock), None);

    let wide = desktop_metrics(prefs);
    let bottom = wide
        .geometry()
        .bottom_dock
        .unwrap_or_else(|| panic!("expected bottom dock"));
    let git_refs = wide
        .splitter_rect(SplitterId::GitRefs)
        .unwrap_or_else(|| panic!("expected git refs rect"));
    let git_details = wide
        .splitter_rect(SplitterId::GitDetails)
        .unwrap_or_else(|| panic!("expected git details rect"));
    assert_eq!(git_refs.origin.y.0, bottom.origin.y.0 + 30.0);
    assert_eq!(git_details.origin.y.0, bottom.origin.y.0 + 30.0);

    let left = wide
        .splitter_rect(SplitterId::LeftDock)
        .unwrap_or_else(|| panic!("expected left dock rect"));
    assert_eq!(
        left.origin.x.0,
        STRIPE_WIDTH_PX
            + PANEL_GAP
            + prefs.effective_left_width(
                1440.0,
                SideDockVisibility {
                    left: true,
                    right: true
                }
            )
    );
}

#[test]
fn drag_away_and_back_clears_dirty_and_reserves_opposite_dock() {
    let prefs = PersistedLayoutPrefs::default();
    let metrics = SplitterLayoutMetrics {
        viewport_width: 900.0,
        viewport_height: 700.0,
        drawer_mode: DrawerMode::Split,
        diff_toolbar_active: true,
        left_open: true,
        right_open: true,
        git_panel_active: false,
        git_refs_visible: false,
        git_details_visible: false,
        prefs,
    };
    let mut state = SplitterDragState::new();
    let _ = state.begin_drag(
        SplitterId::LeftDock,
        Point::new(Px(300.0), Px(200.0)),
        prefs,
    );
    let moved = state
        .update_drag_with_metrics(Point::new(Px(340.0), Px(200.0)), &metrics, &prefs)
        .unwrap_or_else(|| panic!("expected moved prefs"));
    assert!(moved.left_dock_width_px > prefs.left_dock_width_px);
    let back = state
        .update_drag_with_metrics(Point::new(Px(300.0), Px(200.0)), &metrics, &moved)
        .unwrap_or_else(|| panic!("expected return to start"));
    assert_eq!(back, prefs);
    assert_eq!(state.end_drag(), (CaptureRequest::Release, None));

    // Extreme drag with opposite right dock open reserves right min + splitter gap.
    let _ = state.begin_drag(
        SplitterId::LeftDock,
        Point::new(Px(300.0), Px(200.0)),
        prefs,
    );
    let clamped = state
        .update_drag_with_metrics(Point::new(Px(900.0), Px(200.0)), &metrics, &prefs)
        .unwrap_or_else(|| panic!("expected clamped prefs"));
    let body = 900.0 - 2.0 * STRIPE_WIDTH_PX;
    assert!(
        body - clamped.left_dock_width_px - (MIN_RIGHT_DOCK_WIDTH_PX + 16.0)
            >= MIN_CENTER_EDITOR_WIDTH_PX
    );
    let _ = state.cancel_drag();
}
