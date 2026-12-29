// @author kongweiguang
#![deny(unsafe_code)]

//! Wheel routing from the pointer bridge: overlays first, then horizontal/smooth/pane scroll.

use kpui::platform::PlatformEvent;
use kpui::prelude::{EventCtx, Point, Px};

use crate::workbench_app::input::{editor, overlay_dispatch, wheel};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ScrollRegion;

use super::PointerBridgeState;

/// Routes a primary press across all split panes when split mode is active.
pub(super) fn try_handle_split_pane_down(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    now_ms: u64,
    pos: Point<Px>,
) -> Option<kpui::prelude::CaptureRequest> {
    use crate::workbench_app::controller::split_groups::EditorGroupId;
    use crate::workbench_app::input::editor::pointer::pane_hit;
    let (p0, p1) = {
        let c = state.controller.try_borrow().ok()?;
        if !c.split_layout().split_active {
            return None;
        }
        (
            c.visible_line_numbers_for_group(EditorGroupId::Primary),
            c.visible_line_numbers_for_group(EditorGroupId::Secondary),
        )
    };
    let hit = pane_hit::resolve_pane_pointer_target(ctx, pos, &[(0, &p0), (1, &p1)])?;
    if matches!(hit.target, editor::EditorPointerTarget::Outside) {
        return None;
    }
    state.shell.focus_editor();
    let mods = kode_editor::selection_gesture::PointerGestureModifiers {
        shift: bridge.shift_held,
        alt: bridge.alt_held,
    };
    Some(pane_hit::handle_pane_pointer_down(
        state,
        &mut bridge.editor,
        now_ms,
        pos,
        mods,
        hit,
    ))
}

/// Routes overlays first, then `Shift+Wheel`, horizontal wheel, smooth editor wheel, or panes.
pub(super) fn handle_wheel(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    delta_x: f32,
    delta_y: f32,
    now_ms: u64,
) -> bool {
    let wheel_event = PlatformEvent::PointerWheel {
        window: state.window_id,
        delta: Point::new(Px(delta_x), Px(delta_y)),
    };
    if let Some(handled) = overlay_dispatch::try_handle_topmost_overlay(state, &wheel_event) {
        return handled;
    }
    // Horizontal scrolling is pointer-driven: only take it when the pointer hovers the center
    // editor, so a wheel over the Explorer or a dock never scrolls the editor surface.
    let diff_active = state
        .controller
        .try_borrow()
        .is_ok_and(|controller| controller.is_diff_toolbar_active());
    let hovered_region = ctx
        .last_pointer_position()
        .or(state.shell.w6.last_pointer_pos)
        .map_or(ScrollRegion::Editor, |pos| {
            wheel::resolve_scroll_region_from_ctx(&state.shell, ctx, pos, diff_active)
        });
    let pointer_over_editor = hovered_region == ScrollRegion::Editor;
    let split_wheel = if pointer_over_editor && !bridge.shift_held && delta_y != 0.0 {
        let hovered_pane = state.controller.try_borrow().ok().filter(|c| c.split_layout().split_active).and_then(|_| {
            let pos = ctx.last_pointer_position().or(state.shell.w6.last_pointer_pos)?;
            editor::pointer::pane_hit::resolve_hovered_pane_id(ctx, pos, &[0, 1])
        });
        hovered_pane.map(|pane_id| {
            let lines = -f64::from(delta_y) * 3.0;
            editor::pointer::pane_hit::handle_pane_wheel(state, pane_id, lines)
        })
    } else {
        None
    };
    let changed = if let Some(handled) = split_wheel {
        handled
    } else if pointer_over_editor && bridge.shift_held && delta_y != 0.0 {
        editor::handle_horizontal_wheel(state, delta_y)
    } else if pointer_over_editor
        && delta_x != 0.0
        && editor::handle_horizontal_wheel(state, delta_x)
    {
        true
    } else if let Some(changed) =
        super::session::try_smooth_editor_wheel(state, &mut bridge.editor, ctx, delta_y, now_ms)
    {
        changed
    } else {
        wheel::handle_wheel_delta_with_ctx(state, ctx, delta_y)
    };
    super::session::sync_scroll_mirrors(state, &mut bridge.editor);
    changed
}
