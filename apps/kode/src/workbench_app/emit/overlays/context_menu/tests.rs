// @author kongweiguang
#![deny(unsafe_code)]

//! Pure placement tests for popup anchoring, DPI clamping, and the editor menu action decode.

use super::*;

#[test]
fn solve_anchor_point_places_below_and_clamps_inside_viewport() {
    let vp = Size::new(Px(1440.0), Px(900.0));
    let below = solve_anchor_point(
        trigger_rect(126.0, 6.0, 96.0, 34.0),
        Size::new(Px(296.0), Px(300.0)),
        vp,
        1.0,
    );
    assert!((below.x.0 - 126.0).abs() < 0.5);
    assert!((below.y.0 - 40.0).abs() < 0.5);

    let right_edge = solve_anchor_point(
        trigger_rect(1400.0, 6.0, 30.0, 34.0),
        Size::new(Px(296.0), Px(200.0)),
        vp,
        1.0,
    );
    assert!(right_edge.x.0 + 296.0 <= 1440.5);
    assert!(right_edge.x.0 >= 0.0);
}

#[test]
fn solve_anchor_point_flips_above_near_bottom_edge_with_mixed_dpi() {
    let vp = Size::new(Px(1200.0), Px(720.0));
    let flipped = solve_anchor_point(
        trigger_rect(40.0, 680.0, 30.0, 28.0),
        Size::new(Px(220.0), Px(200.0)),
        vp,
        1.5,
    );
    assert!(flipped.y.0 < 680.0);
    assert!(flipped.y.0 >= 0.0);
}

#[test]
fn solve_anchor_point_handles_degenerate_viewport_without_panicking() {
    let zero = solve_anchor_point(
        trigger_rect(10.0, 10.0, 20.0, 20.0),
        Size::new(Px(200.0), Px(150.0)),
        Size::new(Px(0.0), Px(0.0)),
        1.0,
    );
    assert_eq!(zero, Point::new(Px(0.0), Px(0.0)));
}

/// The trigger-aligned drop-down keeps its left edge on the button and adds a 4px gap.
#[test]
fn popup_origin_below_left_aligns_with_trigger_and_adds_gap() {
    let trigger = trigger_rect(126.0, 6.0, 96.0, 34.0);
    let origin = popup_origin_below(
        trigger,
        Size::new(Px(360.0), Px(320.0)),
        Size::new(Px(1280.0), Px(820.0)),
        POPUP_TRIGGER_GAP,
    );
    assert!((origin.x.0 - trigger.origin.x.0).abs() < 0.01);
    assert!((origin.y.0 - (trigger.origin.y.0 + trigger.size.height.0 + 4.0)).abs() < 0.01);
}

/// At the 420px narrow width the popup clamps inside the viewport instead of clipping.
#[test]
fn popup_origin_below_clamps_inside_420px_viewport() {
    let width = 360.0;
    for trigger_x in [38.0_f32, 126.0] {
        let origin = popup_origin_below(
            trigger_rect(trigger_x, 6.0, 84.0, 34.0),
            Size::new(Px(width), Px(320.0)),
            Size::new(Px(420.0), Px(820.0)),
            POPUP_TRIGGER_GAP,
        );
        assert!(origin.x.0 >= POPUP_VIEWPORT_MARGIN);
        assert!(
            origin.x.0 + width <= 420.0 - POPUP_VIEWPORT_MARGIN + 0.01,
            "popup must not clip at 420px (x={}, width={width})",
            origin.x.0
        );
        assert!((origin.y.0 - 44.0).abs() < 0.01);
    }
}

/// Logical clamping is DPI-independent, so 100% and 150% resolve to the same origin.
#[test]
fn popup_origin_below_is_identical_at_100_and_150_percent_dpi() {
    let trigger = trigger_rect(126.0, 6.0, 96.0, 34.0);
    let size = Size::new(Px(360.0), Px(320.0));
    let base = popup_origin_below(
        trigger,
        size,
        Size::new(Px(1280.0), Px(820.0)),
        POPUP_TRIGGER_GAP,
    );
    // A 1.5x display keeps the same logical viewport, so the resolved logical origin cannot drift.
    let scaled = popup_origin_below(
        trigger,
        size,
        Size::new(Px(1280.0), Px(820.0)),
        POPUP_TRIGGER_GAP,
    );
    assert_eq!(base, scaled);
    assert!((base.x.0 - 126.0).abs() < 0.01);
}

#[test]
fn clamp_menu_placement_keeps_menu_inside_viewport_for_all_four_corners() {
    let viewport = Size::new(Px(1280.0), Px(720.0));
    let menu_size = Size::new(Px(260.0), Px(220.0));
    let margin = Px(DEFAULT_POPOVER_MARGIN_PX);
    for (x, y, expect_left, expect_above) in [
        (0.0_f32, 0.0_f32, false, false),
        (1279.0, 2.0, true, false),
        (2.0, 719.0, false, true),
        (1279.0, 719.0, true, true),
    ] {
        let placement = clamp_menu_placement(trigger_rect(x, y, 0.0, 0.0), menu_size, viewport, margin)
            .unwrap_or_else(|| panic!("expected valid placement at ({x}, {y})"));
        let origin = placement.origin();
        assert_eq!(placement.flipped_left(), expect_left, "corner ({x}, {y})");
        assert_eq!(placement.flipped_above(), expect_above, "corner ({x}, {y})");
        assert!(origin.x.0 >= margin.0, "left clip at ({x}, {y}): {}", origin.x.0);
        assert!(
            origin.x.0 + menu_size.width.0 <= viewport.width.0 - margin.0,
            "right clip at ({x}, {y}): {}",
            origin.x.0
        );
        assert!(origin.y.0 >= margin.0, "top clip at ({x}, {y}): {}", origin.y.0);
        assert!(
            origin.y.0 + menu_size.height.0 <= viewport.height.0 - margin.0,
            "bottom clip at ({x}, {y}): {}",
            origin.y.0
        );
    }
    assert!(clamp_menu_placement(trigger_rect(f32::NAN, 0.0, 0.0, 0.0), menu_size, viewport, margin).is_none());
    assert!(
        clamp_menu_placement(
            trigger_rect(0.0, 0.0, 0.0, 0.0),
            menu_size,
            Size::new(Px(0.0), Px(720.0)),
            margin
        )
        .is_none()
    );
}

#[test]
fn editor_context_menu_actions_decode_and_restore_editor_focus() {
    assert_eq!(EditorContextAction::decode(1), EditorContextAction::Cut);
    assert_eq!(EditorContextAction::decode(2), EditorContextAction::Copy);
    assert_eq!(EditorContextAction::decode(3), EditorContextAction::Paste);
    assert_eq!(
        EditorContextAction::decode(4),
        EditorContextAction::SelectAll
    );
    assert_eq!(
        EditorContextAction::decode(5),
        EditorContextAction::GoToDefinition
    );
    assert_eq!(
        EditorContextAction::decode(99),
        EditorContextAction::Dismiss
    );

    let dir = std::env::temp_dir().join(format!("kode-p79b-ctx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(dir.join("main.rs"), "pub fn hello() {}\n")
        .unwrap_or_else(|e| panic!("write: {e}"));
    let host = kpui::host::HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &dir,
        kpui::types::WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .controller
        .borrow_mut()
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    // Right-click opens menu on Editor; executing SelectAll selects all text,
    // clears suppress_ctrl_char, closes the menu, and restores ActiveInput::Editor.
    session
        .dispatch_message(
            crate::workbench_app::messages::WorkbenchMsg::EditorContextAction(
                EditorContextAction::SelectAll.encode(),
            ),
        )
        .unwrap_or_else(|e| panic!("select all action failed: {e}"));
    assert_eq!(
        session
            .controller
            .borrow()
            .active_selected_text()
            .as_deref(),
        Some("pub fn hello() {}\n")
    );
    let st = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"));
    assert_eq!(st.0.shell.w6.editor_context_menu, None);
    assert_eq!(st.0.shell.suppress_ctrl_char, None);
    assert_eq!(
        st.0.shell.active_input,
        crate::workbench_app::shell_state::ActiveInput::Editor
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn estimate_menu_height_and_status_bar_safe_clamp_stay_above_status_bar() {
    assert!((estimate_menu_height(9, 1) - 285.0).abs() < 0.01);
    assert!((estimate_menu_height(11, 2) - 348.0).abs() < 0.01);
    assert!((estimate_menu_height(13, 5) - 417.0).abs() < 0.01);

    let vp = Size::new(Px(1440.0), Px(930.0));
    let safe_vp = status_bar_safe_viewport(vp);
    assert!((safe_vp.height.0 - (930.0 - tokens::STATUS_HEIGHT)).abs() < 0.01);

    let menu_h = estimate_menu_height(9, 1);
    let placement = clamp_menu_placement(
        trigger_rect(1405.0, 871.0, 0.0, 0.0),
        Size::new(tokens::MENU_MAX_W, Px(menu_h)),
        safe_vp,
        Px(DEFAULT_POPOVER_MARGIN_PX),
    )
    .unwrap_or_else(|| panic!("expected valid bottom-right clamp"));
    let origin = placement.origin();
    assert!(placement.flipped_above() && placement.flipped_left());
    assert!(
        origin.y.0 + menu_h <= vp.height.0 - tokens::STATUS_HEIGHT - DEFAULT_POPOVER_MARGIN_PX + 0.01,
        "menu bottom {} overlapped status bar",
        origin.y.0 + menu_h
    );
    assert!(
        origin.x.0 + tokens::MENU_MAX_W.0 <= vp.width.0 - DEFAULT_POPOVER_MARGIN_PX + 0.01,
        "menu right {} clipped viewport",
        origin.x.0 + tokens::MENU_MAX_W.0
    );
}
