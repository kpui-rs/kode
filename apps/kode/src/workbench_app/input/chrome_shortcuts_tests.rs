// @author kongweiguang

//! Unit tests for `chrome_shortcuts` tooltip dismissal re-emit and committed-bounds targeting.

use super::{try_handle_w10_event, update_hover_tooltip};
use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
use crate::workbench_app::messages::WorkbenchState;
use kpui::platform::{PlatformEvent, PointerButton};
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
        None,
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
        None,
        &PlatformEvent::PointerLeft {
            window: WindowId::INVALID,
        },
    );
    assert!(matches!(handled, Some((true, _))));
    assert!(state.w10.tooltip.active().is_none());
}

#[test]
fn primary_press_dismisses_visible_tooltip_immediately_even_off_splitter() {
    let mut state = test_state();
    let now = Instant::now();
    let _ = state.w10.tooltip.on_hover_enter(
        TooltipTargetId::TopbarSearch,
        Rect::from_xywh(1000.0, 4.0, 28.0, 28.0),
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
        None,
        &PlatformEvent::PointerButton {
            window: WindowId::INVALID,
            button: PointerButton::Primary,
            pressed: true,
            position: Point::new(Px(600.0), Px(400.0)),
        },
    );
    assert!(matches!(handled, Some((true, _))));
    assert!(state.w10.tooltip.active().is_none());
}
