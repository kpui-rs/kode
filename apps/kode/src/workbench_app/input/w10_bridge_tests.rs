// @author kongweiguang

//! Unit tests for `w10_bridge` tooltip dismissal re-emit and `LayoutGeometry` targeting.

use super::{hit_test_tooltip_target, try_handle_w10_event, update_hover_tooltip};
use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
use crate::workbench_app::messages::WorkbenchState;
use kpui::platform::PlatformEvent;
use kpui::prelude::{Point, Px, Rect, WindowId};
use std::time::{Duration, Instant};

fn test_state() -> WorkbenchState {
    let controller = crate::workbench_app::KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
        .unwrap_or_else(|e| panic!("controller init failed: {e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(controller)),
        WindowId::INVALID,
    );
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;
    state
}

#[test]
fn tooltip_hover_leave_and_pointer_left_request_redraw_when_visible() {
    let mut state = test_state();
    let now = Instant::now();
    let _ = state.w10.tooltip.on_hover_enter(
        TooltipTargetId::TopbarMenu,
        Rect::from_xywh(0.0, 0.0, 24.0, 24.0),
        now,
    );
    assert!(
        state
            .w10
            .tooltip
            .poll_due(now + Duration::from_secs(1))
            .is_some()
    );
    assert!(state.w10.tooltip.active().is_some());
    assert!(update_hover_tooltip(
        &mut state,
        Point::new(Px(600.0), Px(400.0))
    ));
    assert!(state.w10.tooltip.active().is_none());

    let _ = state.w10.tooltip.on_hover_enter(
        TooltipTargetId::TopbarSettings,
        Rect::from_xywh(1100.0, 4.0, 26.0, 26.0),
        now,
    );
    assert!(
        state
            .w10
            .tooltip
            .poll_due(now + Duration::from_secs(1))
            .is_some()
    );
    let handled = try_handle_w10_event(
        &mut state,
        &PlatformEvent::PointerLeft {
            window: WindowId::INVALID,
        },
    );
    assert!(matches!(handled, Some((true, _))));
    assert!(state.w10.tooltip.active().is_none());
}

#[test]
fn topbar_tooltip_targets_align_with_layout_geometry() {
    let state = test_state();
    assert_eq!(
        hit_test_tooltip_target(&state, Point::new(Px(16.0), Px(17.0))),
        Some(TooltipTargetId::TopbarMenu)
    );
    assert_eq!(
        hit_test_tooltip_target(&state, Point::new(Px(1260.0), Px(17.0))),
        Some(TooltipTargetId::WindowClose)
    );
    assert_eq!(
        hit_test_tooltip_target(&state, Point::new(Px(1230.0), Px(17.0))),
        Some(TooltipTargetId::WindowMaximize)
    );
    assert_eq!(
        hit_test_tooltip_target(&state, Point::new(Px(1200.0), Px(17.0))),
        Some(TooltipTargetId::WindowMinimize)
    );
}
