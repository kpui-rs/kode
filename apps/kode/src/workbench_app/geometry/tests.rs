// @author kongweiguang

//! Headless geometry, responsive clamping, and hit-test invariants for Kode v5 shell.

use super::*;

#[test]
fn geometry_invariants_hold_across_viewports_and_scales() {
    let prefs = PersistedLayoutPrefs::default();
    let input = GeometryInput {
        maximized: false,
        left_open: true,
        right_open: true,
        bottom_open: true,
        bottom_is_git_log: false,
        collapse_progress: 1.0,
    };
    for (vw, vh) in [
        (1280.0_f32, 820.0_f32),
        (1920.0, 1080.0),
        (800.0, 600.0),
        (420.0, 300.0),
    ] {
        let geom = LayoutGeometry::compute(Size::new(Px(vw), Px(vh)), &prefs, input);
        assert!((geom.top_bar.size.height.0 - TOP_BAR).abs() <= 1e-4);
        assert!((geom.left_stripe.size.width.0 - STRIPE_W).abs() <= 1e-4);
        assert!((geom.right_stripe.size.width.0 - STRIPE_W).abs() <= 1e-4);
        assert!((geom.status_bar.size.height.0 - STATUS_HEIGHT).abs() <= 1e-4);
        assert!(geom.editor_area.size.width.0 > 0.0);
        assert!(geom.editor_area.size.height.0 >= EDITOR_MIN_H);

        if let Some(left) = geom.left_dock {
            let gap = geom.editor_area.origin.x.0 - (left.origin.x.0 + left.size.width.0);
            assert!((gap - SPLITTER_LINE_PX).abs() <= 1e-4);
        }
        if let Some(right) = geom.right_dock {
            let gap = right.origin.x.0
                - (geom.editor_area.origin.x.0 + geom.editor_area.size.width.0);
            assert!((gap - SPLITTER_LINE_PX).abs() <= 1e-4);
        }
        if let Some(bottom) = geom.bottom_dock {
            let gap = bottom.origin.y.0
                - (geom.editor_area.origin.y.0 + geom.editor_area.size.height.0);
            assert!((gap - SPLITTER_LINE_PX).abs() <= 1e-4);
        }
        for (id, splitter) in geom.splitters.into_iter().flatten() {
            let thickness = if id == SplitterId::BottomDrawer {
                splitter.size.height.0
            } else {
                splitter.size.width.0
            };
            assert!((thickness - SPLITTER_LINE_PX).abs() <= 1e-4);
        }
        for scale in [1.0_f64, 1.25, 1.5, 2.0] {
            let sf = ScaleFactor::new(scale).unwrap_or_else(|e| panic!("scale {scale}: {e}"));
            let regions = geom.to_hit_test_regions(sf);
            assert!(!regions.is_empty());
        }
    }
}

#[test]
fn shrinking_to_min_window_preserves_persisted_prefs_losslessly() {
    assert_eq!(DEFAULT_WINDOW, (1280.0, 820.0));
    assert_eq!(MIN_WINDOW, (420.0, 300.0));
    assert_eq!(WIN_CONTROLS_W, 88.0);
    let prefs = PersistedLayoutPrefs {
        left_dock_width_px: 340.0,
        right_dock_width_px: 360.0,
        terminal_height_px: 260.0,
        git_log_height_px: 350.0,
        ..PersistedLayoutPrefs::default()
    };
    let snapshot = prefs;
    let input = GeometryInput {
        maximized: false,
        left_open: true,
        right_open: true,
        bottom_open: true,
        bottom_is_git_log: false,
        collapse_progress: 1.0,
    };
    let min_geom = LayoutGeometry::compute(Size::new(Px(420.0), Px(300.0)), &prefs, input);
    assert!(min_geom.left_dock.is_none());
    assert!(min_geom.right_dock.is_none());
    assert!(min_geom.editor_area.size.height.0 >= EDITOR_MIN_H);

    let full_geom = LayoutGeometry::compute(Size::new(Px(1280.0), Px(820.0)), &prefs, input);
    assert_eq!(prefs, snapshot);
    assert_eq!(
        full_geom.left_dock.map(|r| r.size.width.0),
        Some(340.0)
    );
    assert_eq!(
        full_geom.right_dock.map(|r| r.size.width.0),
        Some(360.0)
    );
}

#[test]
fn window_control_hit_test_covers_fitts_maximize_drag_and_client() {
    let prefs = PersistedLayoutPrefs::default();
    let max_geom = LayoutGeometry::compute(
        Size::new(Px(1280.0), Px(820.0)),
        &prefs,
        GeometryInput {
            maximized: true,
            ..GeometryInput::default()
        },
    );
    assert_eq!(
        max_geom.hit_test_window_control(Point::new(Px(1279.0), Px(0.0))),
        WindowControlArea::Close
    );
    let max_btn = max_geom.window_controls[1];
    assert_eq!(
        max_geom.hit_test_window_control(Point::new(
            Px(max_btn.origin.x.0 + 14.0),
            Px(max_btn.origin.y.0 + 14.0),
        )),
        WindowControlArea::Maximize
    );
    assert_eq!(
        max_geom.hit_test_window_control(Point::new(Px(640.0), Px(17.0))),
        WindowControlArea::Drag
    );
    assert_eq!(
        max_geom.hit_test_window_control(Point::new(Px(16.0), Px(17.0))),
        WindowControlArea::None
    );
    assert_eq!(
        max_geom.hit_test_window_control(Point::new(Px(500.0), Px(200.0))),
        WindowControlArea::None
    );
    assert!(max_geom.topbar_right_reserved_width() < 160.0);
}
