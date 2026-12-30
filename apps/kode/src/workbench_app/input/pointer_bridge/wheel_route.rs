// @author kongweiguang
#![deny(unsafe_code)]

//! Wheel routing from the pointer bridge: overlays first, then horizontal/smooth/pane scroll.

use kpui::platform::PlatformEvent;
use kpui::prelude::{EventCtx, Point, Px};

use crate::workbench_app::input::{editor, overlay_dispatch, wheel};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ScrollRegion;

use super::PointerBridgeState;

const TERMINAL_GRID_KEY: kpui::prelude::NodeKey =
    kpui::prelude::NodeKey::from_str("kode/terminal/root").child(2);
const TERMINAL_DIVIDER_BASE: u64 = 450;

/// Active drag state for a split terminal divider (`80 px` minimum pane size).
#[derive(Clone, Copy, Debug)]
pub(super) struct TermDividerDrag {
    divider_idx: usize,
    start_px: f32,
    total_px: f32,
    horizontal: bool,
}

/// Starts dragging a split terminal divider when primary press lands on `child(450 + idx)`.
pub(super) fn try_handle_terminal_divider_down(
    state: &WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> bool {
    use crate::workbench_app::terminal::layout_state::SplitAxis;
    let Some(grid_rect) = ctx.node_bounds(kpui::prelude::LocalNodeKey::semantic(TERMINAL_GRID_KEY))
    else {
        return false;
    };
    let Ok(c) = state.controller.try_borrow() else {
        return false;
    };
    let Some(axis) = c.terminal_slot().split_axis_active() else {
        return false;
    };
    let horizontal = axis == SplitAxis::Horizontal;
    let (start_px, total_px) = if horizontal {
        (grid_rect.origin.y.0, grid_rect.size.height.0)
    } else {
        (grid_rect.origin.x.0, grid_rect.size.width.0)
    };
    for idx in 0..8_usize {
        let key = TERMINAL_GRID_KEY.child(TERMINAL_DIVIDER_BASE + idx as u64);
        if let Some(rect) = ctx.node_bounds(kpui::prelude::LocalNodeKey::semantic(key))
            && pos.x.0 >= rect.origin.x.0 - 3.0
            && pos.x.0 <= rect.origin.x.0 + rect.size.width.0 + 3.0
            && pos.y.0 >= rect.origin.y.0 - 3.0
            && pos.y.0 <= rect.origin.y.0 + rect.size.height.0 + 3.0
        {
            bridge.term_divider_drag = Some(TermDividerDrag {
                divider_idx: idx,
                start_px,
                total_px,
                horizontal,
            });
            return true;
        }
    }
    false
}

/// Updates the active split terminal divider ratio on pointer movement.
pub(super) fn handle_terminal_divider_move(
    state: &mut WorkbenchState,
    drag: TermDividerDrag,
    pos: Point<Px>,
) -> bool {
    let ptr = if drag.horizontal { pos.y.0 } else { pos.x.0 };
    state
        .controller
        .try_borrow_mut()
        .is_ok_and(|mut c| c.terminal_slot_mut().drag_split_divider(drag.divider_idx, ptr, drag.start_px, drag.total_px))
}

/// Forwards live pointer moves to the Explorer 4px drag threshold and copy-mode badge.
pub(super) fn update_explorer_drag_move(state: &mut WorkbenchState, bridge: &PointerBridgeState, pos: Point<Px>) -> bool {
    crate::workbench_app::messages::explorer_drag::update_drag_pointer(
        state,
        pos.x.0,
        pos.y.0,
        bridge.ctrl_held || bridge.alt_held,
    )
}

/// Polls Explorer 600ms auto-expand and edge auto-scroll bands on `IdleTimeout`.
pub(super) fn poll_explorer_drag_idle(state: &mut WorkbenchState, ctx: &EventCtx<'_>) -> bool {
    let Some(pos) = ctx.last_pointer_position().or(state.shell.w6.last_pointer_pos) else {
        return false;
    };
    let h = state.shell.viewport_height.max(120.0);
    crate::workbench_app::messages::explorer_drag::poll_drag_tick(
        state,
        std::time::Instant::now(),
        pos.y.0,
        64.0,
        h - 24.0,
    )
    .is_some()
}

/// Syncs live committed trigger bounds for Settings dropdowns so menus anchor with zero drift.
pub(super) fn sync_settings_dropdown_rects(state: &WorkbenchState, ctx: &EventCtx<'_>) {
    use crate::workbench_app::emit::overlays::settings::dropdown::{
        SettingsDropdownId, clear_committed_trigger_rects, record_committed_trigger_rect,
    };
    if !state.shell.settings_open {
        clear_committed_trigger_rects();
        return;
    }
    const ALL: [SettingsDropdownId; 9] = [
        SettingsDropdownId::UiZoom,
        SettingsDropdownId::UiFontSize,
        SettingsDropdownId::UiLanguage,
        SettingsDropdownId::RenderWhitespace,
        SettingsDropdownId::CursorStyle,
        SettingsDropdownId::EditorFontFamily,
        SettingsDropdownId::TerminalShell,
        SettingsDropdownId::TerminalCloseConfirm,
        SettingsDropdownId::KeymapPreset,
    ];
    for id in ALL {
        if let Some(rect) = ctx.node_bounds(kpui::prelude::LocalNodeKey::semantic(id.trigger_node_key())) {
            record_committed_trigger_rect(id, rect);
        }
    }
}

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
        // Clicking blank space below the last visible line inside a split pane still focuses it.
        let changed = pane_hit::focus_pane_group(state, hit.pane_id);
        if changed {
            state.shell.focus_editor();
        }
        return changed.then_some(kpui::prelude::CaptureRequest::Keep);
    }
    state.shell.focus_editor();
    let mods = kode_editor::selection_gesture::PointerGestureModifiers {
        shift: bridge.shift_held,
        alt: bridge.alt_held,
    };
    let pane_width_px = ctx
        .node_bounds(kpui::prelude::LocalNodeKey::semantic(hit.surface_key))
        .map(|b| b.size.width.0);
    Some(pane_hit::handle_pane_pointer_down_with_width(
        state,
        &mut bridge.editor,
        now_ms,
        pos,
        mods,
        hit,
        pane_width_px,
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
            // Convert platform wheel units (40 px/line) to match single-pane scrolling.
            let raw = -f64::from(delta_y) / editor::pointer::wheel_inertia::WHEEL_PX_PER_LINE;
            let step = raw.round();
            let lines = if step == 0.0 {
                if delta_y > 0.0 { -1.0 } else { 1.0 }
            } else {
                step
            };
            let visible_override = ctx
                .node_bounds(kpui::prelude::LocalNodeKey::semantic(
                    crate::workbench_app::emit::editor::split::pane_surface_key(pane_id),
                ))
                .and_then(|bounds| {
                    let row_h = state
                        .controller
                        .try_borrow()
                        .ok()
                        .map(|c| c.editor_row_height_px())
                        .filter(|h| h.is_finite() && *h > 0.0)?;
                    Some((bounds.size.height.0 / row_h).ceil().max(1.0) as usize)
                });
            editor::pointer::pane_hit::handle_pane_wheel_with_visible(
                state,
                pane_id,
                lines,
                visible_override,
            )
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
