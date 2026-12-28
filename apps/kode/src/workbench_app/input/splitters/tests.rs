// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for committed-bounds splitter drag clamping, capture transitions, and overrides.

use super::*;

fn desktop_constraints() -> SplitterDragConstraints {
    SplitterDragConstraints {
        body_width: 1376.0,
        workbench_height: 760.0,
        git_body_width: 1376.0,
        viewport_width: 1440.0,
        left_open: true,
        right_open: true,
        git_refs_visible: true,
        git_details_visible: true,
    }
}

#[test]
fn double_click_resets_only_the_target_splitter_to_its_default() {
    let defaults = PersistedLayoutPrefs::default();
    let mut custom = defaults;
    custom.left_dock_width_px = defaults.left_dock_width_px + 40.0;
    custom.right_dock_width_px = defaults.right_dock_width_px + 30.0;
    let custom = custom.sanitized();
    let point = Point::new(Px(300.0), Px(200.0));
    let mut state = SplitterDragState::new();

    let _ = state.begin_drag(SplitterId::LeftDock, point, custom);
    let _ = state.end_drag();
    let _ = state.begin_drag(SplitterId::LeftDock, point, custom);
    let reset = state
        .take_pending_reset()
        .unwrap_or_else(|| panic!("double click must schedule a default-size reset"));
    assert_eq!(reset.left_dock_width_px, defaults.left_dock_width_px);
    assert_eq!(reset.right_dock_width_px, custom.right_dock_width_px);
    assert!(
        state.take_pending_reset().is_none(),
        "reset payload is consumed once"
    );
    let _ = state.end_drag();

    // A different boundary pressed inside the interval is a fresh drag, not a reset.
    let _ = state.begin_drag(SplitterId::RightDock, point, custom);
    assert!(state.take_pending_reset().is_none());
    assert_eq!(state.active_drag(), Some(SplitterId::RightDock));
    let _ = state.cancel_drag();
}

#[test]
fn drag_clamps_keep_center_editor_and_bottom_drawer_usable() {
    let prefs = PersistedLayoutPrefs::default();
    let mut constraints = desktop_constraints();
    constraints.body_width = 936.0;
    constraints.workbench_height = 640.0;
    constraints.viewport_width = 1000.0;
    constraints.right_open = false;
    let mut state = SplitterDragState::new();

    assert_eq!(
        state.begin_drag(
            SplitterId::LeftDock,
            Point::new(Px(300.0), Px(200.0)),
            prefs
        ),
        CaptureRequest::Start
    );
    let updated = state
        .update_drag_with_constraints(Point::new(Px(950.0), Px(200.0)), &constraints, &prefs)
        .unwrap_or_else(|| panic!("expected clamped left dock update"));
    assert_eq!(updated.left_dock_width_px, MAX_LEFT_DOCK_WIDTH_PX);
    assert!(
        constraints.body_width - updated.left_dock_width_px - DOCK_SPLITTER_GAP_PX
            >= MIN_CENTER_EDITOR_WIDTH_PX
    );
    let (cap, committed) = state.end_drag();
    assert_eq!(cap, CaptureRequest::Release);
    assert_eq!(committed, Some(updated));

    let _ = state.begin_drag(
        SplitterId::BottomDrawer,
        Point::new(Px(500.0), Px(450.0)),
        prefs,
    );
    let bottom_updated = state
        .update_drag_with_constraints(Point::new(Px(500.0), Px(900.0)), &constraints, &prefs)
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
    let constraints = desktop_constraints();
    let mut state = SplitterDragState::new();

    let _ = state.begin_drag(
        SplitterId::RightDock,
        Point::new(Px(1100.0), Px(300.0)),
        prefs,
    );
    let widened = state
        .update_drag_with_constraints(Point::new(Px(1040.0), Px(300.0)), &constraints, &prefs)
        .unwrap_or_else(|| panic!("expected widened right dock"));
    assert_eq!(
        widened.right_dock_width_px,
        prefs.right_dock_width_px + 60.0
    );
    let _ = state.end_drag();

    let _ = state.begin_drag(
        SplitterId::GitDetails,
        Point::new(Px(1100.0), Px(700.0)),
        prefs,
    );
    let git_widened = state
        .update_drag_with_constraints(Point::new(Px(1060.0), Px(700.0)), &constraints, &prefs)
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
fn drag_away_and_back_clears_dirty_and_reserves_opposite_dock() {
    let prefs = PersistedLayoutPrefs::default();
    let constraints = SplitterDragConstraints {
        body_width: 836.0,
        workbench_height: 640.0,
        git_body_width: 836.0,
        viewport_width: 900.0,
        left_open: true,
        right_open: true,
        git_refs_visible: false,
        git_details_visible: false,
    };
    let mut state = SplitterDragState::new();
    let _ = state.begin_drag(
        SplitterId::LeftDock,
        Point::new(Px(300.0), Px(200.0)),
        prefs,
    );
    let moved = state
        .update_drag_with_constraints(Point::new(Px(340.0), Px(200.0)), &constraints, &prefs)
        .unwrap_or_else(|| panic!("expected moved prefs"));
    assert!(moved.left_dock_width_px > prefs.left_dock_width_px);
    let back = state
        .update_drag_with_constraints(Point::new(Px(300.0), Px(200.0)), &constraints, &moved)
        .unwrap_or_else(|| panic!("expected return to start"));
    assert_eq!(back, prefs);
    assert_eq!(state.end_drag(), (CaptureRequest::Release, None));

    let _ = state.begin_drag(
        SplitterId::LeftDock,
        Point::new(Px(300.0), Px(200.0)),
        prefs,
    );
    let clamped = state
        .update_drag_with_constraints(Point::new(Px(900.0), Px(200.0)), &constraints, &prefs)
        .unwrap_or_else(|| panic!("expected clamped prefs"));
    assert!(
        constraints.body_width - clamped.left_dock_width_px - (MIN_RIGHT_DOCK_WIDTH_PX + 16.0)
            >= MIN_CENTER_EDITOR_WIDTH_PX
    );
    let _ = state.cancel_drag();
}

#[test]
fn splitter_hit_styles_emit_resize_cursors_and_generous_hit_band() {
    use kpui::prelude::CursorIcon;
    let colors = crate::workbench_app::theme::DARK;
    let vertical = styles::hit_style_entry(colors, true);
    let horizontal = styles::hit_style_entry(colors, false);
    assert_eq!(vertical.cursor(), Some(CursorIcon::EwResize));
    assert_eq!(horizontal.cursor(), Some(CursorIcon::NsResize));
    assert!((4.0..=6.0).contains(&SPLITTER_HIT_PX));
    let left_rect = Rect {
        origin: Point::new(Px(260.0), Px(40.0)),
        size: kpui::types::Size::new(Px(SPLITTER_HIT_PX), Px(600.0)),
    };
    assert!(rect_contains_with_slop(
        left_rect,
        SplitterId::LeftDock,
        Point::new(Px(255.0), Px(120.0))
    ));
    assert!(rect_contains_with_slop(
        left_rect,
        SplitterId::RightDock,
        Point::new(Px(269.0), Px(120.0))
    ));
    let bottom_rect = Rect {
        origin: Point::new(Px(40.0), Px(500.0)),
        size: kpui::types::Size::new(Px(900.0), Px(SPLITTER_HIT_PX)),
    };
    assert!(rect_contains_with_slop(
        bottom_rect,
        SplitterId::BottomDrawer,
        Point::new(Px(200.0), Px(507.0))
    ));
}
