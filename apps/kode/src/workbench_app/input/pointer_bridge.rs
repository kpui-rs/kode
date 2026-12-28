// @author kongweiguang
#![deny(unsafe_code)]

//! `EventCtx` bridge for editor/terminal pointer selection, `Shift` gestures, and IME alignment.

use kpui::platform::{PlatformCommand, PlatformEvent, PointerButton};
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};

use super::editor::pointer::{
    PointerSelectionState, handle_pointer_cancel_or_blur, handle_pointer_down_with_mods,
    handle_pointer_move, handle_pointer_up, resolve_pointer_target, scrollbar, session,
};
use super::filter::editor_owns_input;
use super::ime;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

use super::pointer_input::{rect_contains, resolve_tab_hit, visible_editor_line_numbers};
use super::pointer_terminal::{handle_editor_secondary_down, try_open_terminal_link};

const EDITOR_SURFACE_KEY: NodeKey = NodeKey::from_str("kode/editor/surface");
const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);
const TERMINAL_ROW_KEY_BASE: u64 = 100;
/// Tracks transient pointer gesture state owned by `WorkbenchApp`.
#[derive(Clone, Debug, Default)]
pub(crate) struct PointerBridgeState {
    pub(crate) editor: PointerSelectionState,
    pub(super) shift_held: bool,
    pub(super) ctrl_held: bool,
    pub(super) alt_held: bool,
    terminal_dragging: bool,
    terminal_visible_rows: usize,
    middle_down_tab: Option<u64>,
}
impl PointerBridgeState {
    /// Creates an idle pointer bridge state.
    pub(crate) fn new() -> Self {
        Self {
            terminal_visible_rows: 24,
            ..Self::default()
        }
    }
}

/// Routes one platform event with committed-frame `EventCtx` geometry and IME tracking.
#[allow(
    clippy::too_many_lines,
    reason = "Flat event dispatch with early unified input routing and overlay geometry gates"
)]
pub(crate) fn handle_event_with_ctx(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    last_ime_area: &mut Option<Rect<Px>>,
    event: &PlatformEvent,
    ctx: &EventCtx<'_>,
    now_ms: u64,
) -> (bool, CaptureRequest) {
    if matches!(
        event,
        PlatformEvent::KeyInput { .. }
            | PlatformEvent::TextInput { .. }
            | PlatformEvent::ImeComposition { .. }
            | PlatformEvent::ImeCompositionUpdate { .. }
    ) {
        let (rebuild, capture) =
            super::pointer_input::handle_input_event_routed(state, bridge, event, ctx);
        if state.window_id.is_defined() {
            super::ime_area::sync_ime_cursor_area(state, ctx, state.window_id, last_ime_area);
        }
        return (rebuild, capture);
    }
    let overlay_changed =
        super::notification_pointer::sync_notification_overlay_pointer(state, event, ctx);
    let (link_changed, link_consumed) =
        super::editor::hover::handle_event(state, bridge.ctrl_held, event, ctx);
    if link_consumed {
        return (true, CaptureRequest::Keep);
    }
    if let Some((rebuild, cap)) =
        super::chrome_shortcuts::try_handle_w10_event(state, Some(ctx), event)
    {
        return (rebuild || link_changed || overlay_changed, cap);
    }
    let w10_idle = matches!(event, PlatformEvent::IdleTimeout)
        && (super::chrome_shortcuts::poll_w10_idle(state)
            || session::poll_wheel_inertia(state, &mut bridge.editor, now_ms)
            || session::poll_edge_scroll(state, &mut bridge.editor, ctx, now_ms));
    if let Some(handled) =
        super::diff_lsp_events::try_handle_w9_event(state, Some(ctx), event, bridge.shift_held)
    {
        return (
            handled || w10_idle || link_changed || overlay_changed,
            CaptureRequest::Keep,
        );
    }
    if let Some(handled) = super::dialog_events::try_handle_w8_event(state, event) {
        return (
            handled || w10_idle || link_changed || overlay_changed,
            CaptureRequest::Keep,
        );
    }
    let mut capture = CaptureRequest::Keep;
    let rebuild = match event {
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: true,
            position,
            ..
        } if !super::has_blocking_overlay(state) => {
            state.shell.w6.editor_context_menu = None;
            handle_primary_down(state, bridge, ctx, now_ms, *position, &mut capture)
        }
        PlatformEvent::PointerButton {
            button: PointerButton::Secondary,
            pressed: true,
            position,
            ..
        } if !super::has_blocking_overlay(state)
            && !super::notification_pointer::pointer_over_notification_overlay(ctx, *position) =>
        {
            handle_editor_secondary_down(state, ctx, *position, &visible_editor_line_numbers(state))
        }
        PlatformEvent::PointerMoved { position, .. } => {
            handle_pointer_moved(state, bridge, ctx, now_ms, *position, &mut capture)
        }
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: false,
            position,
            ..
        } => handle_primary_up(state, bridge, ctx, *position, &mut capture),
        PlatformEvent::PointerButton {
            button: PointerButton::Middle,
            pressed: true,
            position,
            ..
        } if !super::has_blocking_overlay(state) => {
            bridge.middle_down_tab = resolve_tab_hit(state, ctx, *position);
            bridge.middle_down_tab.is_some()
        }
        PlatformEvent::PointerButton {
            button: PointerButton::Middle,
            pressed: false,
            position,
            ..
        } => {
            let down = bridge.middle_down_tab.take();
            down.filter(|&id| resolve_tab_hit(state, ctx, *position) == Some(id))
                .is_some_and(|id| {
                    super::tabs::handle_middle_click_close(
                        state,
                        kode_core::services::ViewId::new(id),
                    )
                })
        }
        PlatformEvent::PointerCaptureLost { .. }
        | PlatformEvent::Focused { focused: false, .. } => {
            *last_ime_area = None;
            handle_capture_lost_or_blur(state, bridge, event, &mut capture)
        }
        PlatformEvent::Focused { focused: true, .. } => {
            *last_ime_area = None;
            false
        }
        PlatformEvent::PointerWheel { delta, .. } if !super::has_blocking_overlay(state) => {
            handle_wheel(state, bridge, ctx, delta.x.0, delta.y.0, now_ms)
        }
        _ => super::handle_platform_event_without_w9(state, event),
    };
    if state.window_id.is_defined() {
        super::ime_area::sync_ime_cursor_area(state, ctx, state.window_id, last_ime_area);
    }
    (
        rebuild || w10_idle || link_changed || overlay_changed,
        capture,
    )
}

/// Routes key, text, and IME events through the single unified input entry.
/// Clears transient pointer gestures on blur and delegates non-input cleanup.
fn handle_capture_lost_or_blur(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    event: &PlatformEvent,
    capture: &mut CaptureRequest,
) -> bool {
    bridge.shift_held = false;
    bridge.ctrl_held = false;
    bridge.alt_held = false;
    bridge.middle_down_tab = None;
    ime::clear_ime_state(state, Some(&mut bridge.editor));
    let (w10_rebuild, w10_cap) = super::chrome_shortcuts::cancel_w10_on_blur(state);
    let ed_cap = handle_pointer_cancel_or_blur(state, &mut bridge.editor);
    let term_cap = clear_terminal_drag(state, bridge);
    *capture = if [w10_cap, ed_cap, term_cap].contains(&CaptureRequest::Release) {
        CaptureRequest::Release
    } else {
        CaptureRequest::Keep
    };
    let base = super::handle_platform_event_without_w9(state, event);
    base || w10_rebuild || *capture != CaptureRequest::Keep
}

/// Routes primary pointer down into the Find bar, terminal drag, or editor caret selection.
fn handle_primary_down(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    now_ms: u64,
    position: Point<Px>,
    capture: &mut CaptureRequest,
) -> bool {
    if super::routing::focus_find_bar_from_pointer(state, ctx, position) {
        return true;
    }
    if super::notification_pointer::pointer_over_notification_overlay(ctx, position) {
        return false;
    }
    if let Some((row_idx, col, visible_rows)) = resolve_terminal_hit(state, ctx, position) {
        state.shell.active_input = ActiveInput::Terminal;
        if bridge.ctrl_held
            && try_open_terminal_link(state, ctx, position, row_idx, col, visible_rows)
        {
            return true;
        }
        bridge.terminal_dragging = true;
        bridge.terminal_visible_rows = visible_rows;
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            *capture = c
                .terminal_slot_mut()
                .begin_selection_drag(row_idx, col, visible_rows);
        }
        return true;
    }
    if editor_owns_input(state)
        || (state.shell.w6.explorer_tree_focused && state.shell.active_input == ActiveInput::Editor)
    {
        if let Some(sb_cap) =
            scrollbar::handle_scrollbar_down(state, &mut bridge.editor, ctx, position)
        {
            *capture = sb_cap;
            return true;
        }
        let visible = visible_editor_line_numbers(state);
        let target = resolve_pointer_target(ctx, position, &visible);
        if !matches!(target, super::editor::EditorPointerTarget::Outside) {
            state.shell.w6.explorer_tree_focused = false;
            state.shell.w6.explorer_click.reset();
            let p7_mods = session::PointerModKeys {
                shift: bridge.shift_held,
                ctrl: bridge.ctrl_held,
                alt: bridge.alt_held,
            };
            if let Some(c) = session::try_p7_primary_down(
                state,
                &mut bridge.editor,
                now_ms,
                position,
                p7_mods,
                target,
            ) {
                *capture = c;
                return true;
            }
            let mods = kode_editor::selection_gesture::PointerGestureModifiers {
                shift: bridge.shift_held,
                alt: bridge.alt_held,
            };
            *capture = handle_pointer_down_with_mods(
                state,
                &mut bridge.editor,
                now_ms,
                position,
                mods,
                target,
            );
            return true;
        }
    }
    false
}

/// Extends active terminal or editor drag selection on pointer movement.
fn handle_pointer_moved(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    now_ms: u64,
    position: Point<Px>,
    capture: &mut CaptureRequest,
) -> bool {
    state.shell.w6.last_pointer_pos = Some(position);
    super::wheel::track_hover_region_from_ctx(state, ctx, position);
    session::update_tab_width_lock_on_move(state, ctx, position);
    if bridge.editor.scrollbar_drag.is_some() {
        *capture = scrollbar::handle_scrollbar_move(state, &mut bridge.editor, position);
        return true;
    }
    if bridge.terminal_dragging {
        if let Some((row_idx, col, visible_rows)) = resolve_terminal_hit(state, ctx, position)
            && let Ok(mut controller) = state.controller.try_borrow_mut()
        {
            *capture =
                controller
                    .terminal_slot_mut()
                    .update_selection_drag(row_idx, col, visible_rows);
        }
        return true;
    }
    if bridge.editor.column_selection.is_some() || bridge.editor.move_text_drag.is_some() {
        let visible = visible_editor_line_numbers(state);
        let target = resolve_pointer_target(ctx, position, &visible);
        if let Some(c) = session::try_p7_pointer_move(state, &mut bridge.editor, position, target) {
            *capture = c;
            return true;
        }
    }
    if bridge.editor.active_drag().is_some() {
        let visible = visible_editor_line_numbers(state);
        let target = resolve_pointer_target(ctx, position, &visible);
        let bounds = ctx.node_bounds(LocalNodeKey::semantic(EDITOR_SURFACE_KEY));
        *capture = handle_pointer_move(state, &mut bridge.editor, now_ms, position, target, bounds);
        return true;
    }
    false
}

/// Finishes active terminal or editor drag selection and releases pointer capture.
fn handle_primary_up(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    position: Point<Px>,
    capture: &mut CaptureRequest,
) -> bool {
    if bridge.terminal_dragging {
        bridge.terminal_dragging = false;
        let (row_idx, col, visible_rows) = resolve_terminal_hit(state, ctx, position).unwrap_or((
            0,
            0,
            bridge.terminal_visible_rows,
        ));
        let mut copied = None;
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            *capture = c
                .terminal_slot_mut()
                .end_selection_drag(row_idx, col, visible_rows);
            // Copy-on-select mirrors Winc/xterm ergonomics when drag completes non-empty.
            copied = c.terminal_slot().selected_text();
        }
        if let Some(text) = copied {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
        }
        return true;
    }
    if bridge.editor.scrollbar_drag.is_some() {
        *capture = scrollbar::handle_scrollbar_up(&mut bridge.editor);
        return true;
    }
    if let Some(c) = session::try_p7_pointer_up(state, &mut bridge.editor, bridge.ctrl_held) {
        *capture = c;
        return true;
    }
    if bridge.editor.active_drag().is_some() {
        *capture = handle_pointer_up(state, &mut bridge.editor);
        return true;
    }
    false
}

/// Cancels any active terminal selection drag on blur or capture loss.
fn clear_terminal_drag(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
) -> CaptureRequest {
    if !bridge.terminal_dragging {
        return CaptureRequest::Keep;
    }
    bridge.terminal_dragging = false;
    state
        .controller
        .try_borrow_mut()
        .map_or(CaptureRequest::Release, |mut controller| {
            controller.terminal_slot_mut().clear_selection()
        })
}

/// Routes `Shift+Wheel` or horizontal deltas into `scroll_col`, smooth `f64` wheel into editor.
fn handle_wheel(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    delta_x: f32,
    delta_y: f32,
    now_ms: u64,
) -> bool {
    if bridge.shift_held && delta_y != 0.0 {
        return super::editor::handle_horizontal_wheel(state, delta_y);
    }
    if delta_x != 0.0 && super::editor::handle_horizontal_wheel(state, delta_x) {
        return true;
    }
    if let Some(changed) =
        session::try_smooth_editor_wheel(state, &mut bridge.editor, ctx, delta_y, now_ms)
    {
        return changed;
    }
    super::wheel::handle_wheel_delta_with_ctx(state, ctx, delta_y)
}

/// Resolves a window-logical pointer position inside the visible terminal grid.
fn resolve_terminal_hit(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) -> Option<(usize, usize, usize)> {
    let diff = super::diff_toolbar_active(state);
    if !state
        .shell
        .is_panel_effectively_visible(PanelId::Terminal, diff)
    {
        return None;
    }
    let grid_bounds = ctx.node_bounds(LocalNodeKey::semantic(TERMINAL_GRID_KEY))?;
    if !rect_contains(grid_bounds, pt) {
        return None;
    }
    let visible_rows = super::super::emit::bottom::MAX_TERMINAL_VISIBLE_ROWS;
    let term_rows = state
        .controller
        .try_borrow()
        .ok()
        .map_or(visible_rows, |c| {
            c.terminal_visible_rows().clamp(1, visible_rows)
        });
    for row_idx in 0..term_rows {
        let row_key = TERMINAL_GRID_KEY.child(TERMINAL_ROW_KEY_BASE.saturating_add(row_idx as u64));
        let Some(row_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key)) else {
            break;
        };
        if pt.y.0 >= row_bounds.origin.y.0
            && pt.y.0 < row_bounds.origin.y.0 + row_bounds.size.height.0
        {
            let text_key = LocalNodeKey::semantic(row_key.child(2));
            let cell_w = crate::workbench_app::font_metrics::mono_cell_width_px(
                crate::workbench_app::chrome::tokens::CODE_FONT,
            );
            let (col, max_rows) = state.controller.try_borrow().ok().map_or(
                (
                    ((pt.x.0 - row_bounds.origin.x.0).max(0.0) / cell_w).floor() as usize,
                    term_rows,
                ),
                |c| {
                    let screen = c.terminal_slot().screen_view(term_rows);
                    let row_text = screen.lines.get(row_idx).map_or("", String::as_str);
                    let cell_col = ctx
                        .text_hit_test(text_key, pt)
                        .map(|caret| {
                            crate::workbench_app::terminal::byte_offset_to_cell_col(
                                row_text,
                                caret.byte_offset(),
                            )
                        })
                        .unwrap_or_else(|| {
                            let rel_x = (pt.x.0 - row_bounds.origin.x.0).max(0.0);
                            (rel_x / cell_w).floor() as usize
                        });
                    (cell_col, term_rows)
                },
            );
            return Some((row_idx, col, max_rows));
        }
    }
    None
}

/// Checks whether a logical point falls inside a rectangle.
#[cfg(test)]
pub(super) use super::pointer_input::{handle_key_event_for_test, handle_text_with_ime_for_test};

#[cfg(test)]
#[path = "tests_wp_p5.rs"]
mod tests_wp_p5;
