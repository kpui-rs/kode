// @author kongweiguang
#![deny(unsafe_code)]

//! `EventCtx` bridge for editor/terminal pointer selection, `Shift` gestures, and IME alignment.

use kpui::platform::{PlatformCommand, PlatformEvent, PointerButton};
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect, WindowId};

use super::editor::pointer::{
    PointerSelectionState, compute_ime_cursor_area, handle_pointer_cancel_or_blur,
    handle_pointer_down_with_mods, handle_pointer_move, handle_pointer_up, resolve_pointer_target,
    scrollbar, session,
};
use super::ime;
use super::filter::editor_owns_input;
use crate::workbench_app::chrome::tokens::TERMINAL_CELL_WIDTH_FALLBACK_PX;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

const VK_SHIFT: u32 = 0x10;
const VK_CONTROL: u32 = 0x11;
const VK_MENU: u32 = 0x12;
const EDITOR_SURFACE_KEY: NodeKey = NodeKey::from_str("kode/editor/surface");
const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);
const TERMINAL_ROW_KEY_BASE: u64 = 100;

/// Tracks transient pointer gesture state owned by `WorkbenchApp`.
#[derive(Clone, Debug, Default)]
pub(crate) struct PointerBridgeState {
    pub(crate) editor: PointerSelectionState,
    shift_held: bool,
    ctrl_held: bool,
    alt_held: bool,
    terminal_dragging: bool,
    terminal_visible_rows: usize,
}

impl PointerBridgeState {
    /// Creates an idle pointer bridge state.
    pub(crate) fn new() -> Self {
        Self { terminal_visible_rows: 24, ..Self::default() }
    }
}

/// Routes one platform event with committed-frame `EventCtx` geometry and IME tracking.
pub(crate) fn handle_event_with_ctx(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    last_ime_area: &mut Option<Rect<Px>>,
    event: &PlatformEvent,
    ctx: &EventCtx<'_>,
    now_ms: u64,
) -> (bool, CaptureRequest) {
    if let Some((rebuild, cap)) = super::chrome_shortcuts::try_handle_w10_event(state, Some(ctx), event) {
        return (rebuild, cap);
    }
    let w10_idle = matches!(event, PlatformEvent::IdleTimeout)
        && (super::chrome_shortcuts::poll_w10_idle(state)
            || session::poll_wheel_inertia(state, &mut bridge.editor, now_ms));
    if let Some(handled) =
        super::diff_lsp_events::try_handle_w9_event(state, Some(ctx), event, bridge.shift_held)
    {
        return (handled || w10_idle, CaptureRequest::Keep);
    }
    if let Some(handled) = super::dialog_events::try_handle_w8_event(state, event) {
        return (handled || w10_idle, CaptureRequest::Keep);
    }
    let mut capture = CaptureRequest::Keep;
    let rebuild = match event {
        PlatformEvent::KeyInput { virtual_key: VK_SHIFT, pressed, .. } => { bridge.shift_held = *pressed; false }
        PlatformEvent::KeyInput { virtual_key: VK_CONTROL, pressed, .. } => { bridge.ctrl_held = *pressed; false }
        PlatformEvent::KeyInput { virtual_key: VK_MENU, pressed, .. } => { bridge.alt_held = *pressed; false }
        PlatformEvent::ImeComposition { composition, .. } => { ime::apply_ime_text(state, Some(&mut bridge.editor), composition); true }
        PlatformEvent::ImeCompositionUpdate { state: comp, .. } => { ime::apply_ime_update(state, Some(&mut bridge.editor), comp); true }
        PlatformEvent::PointerButton { button: PointerButton::Primary, pressed: true, position, .. } if !super::has_blocking_overlay(state) => {
            handle_primary_down(state, bridge, ctx, now_ms, *position, &mut capture)
        }
        PlatformEvent::PointerMoved { position, .. } => handle_pointer_moved(state, bridge, ctx, now_ms, *position, &mut capture),
        PlatformEvent::PointerButton { button: PointerButton::Primary, pressed: false, position, .. } => {
            handle_primary_up(state, bridge, ctx, *position, &mut capture)
        }
        PlatformEvent::PointerCaptureLost { .. } | PlatformEvent::Focused { focused: false, .. } => {
            handle_capture_lost_or_blur(state, bridge, event, &mut capture)
        }
        PlatformEvent::KeyInput { pressed: true, virtual_key, modifiers, .. } => {
            let mods = kode_editor::selection_gesture::PointerGestureModifiers { shift: bridge.shift_held, alt: bridge.alt_held };
            session::intercept_editor_key(state, &mut bridge.editor, *virtual_key, *modifiers, mods)
                .map_or_else(|| handle_key_event(state, bridge, event, *virtual_key, *modifiers), |(r, c)| { capture = c; r })
        }
        PlatformEvent::TextInput { text, .. } => handle_text_with_ime(state, text, bridge.editor.is_ime_composing()),
        PlatformEvent::PointerWheel { delta, .. } if !super::has_blocking_overlay(state) => {
            handle_wheel(state, bridge, ctx, delta.x.0, delta.y.0, now_ms)
        }
        _ => super::handle_platform_event_without_w9(state, event),
    };
    if state.window_id.is_defined() {
        sync_ime_cursor_area(state, ctx, state.window_id, last_ime_area);
    }
    (rebuild || w10_idle, capture)
}

fn handle_capture_lost_or_blur(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    event: &PlatformEvent,
    capture: &mut CaptureRequest,
) -> bool {
    bridge.shift_held = false;
    bridge.ctrl_held = false;
    bridge.alt_held = false;
    ime::clear_ime_state(state, Some(&mut bridge.editor));
    let (w10_rebuild, w10_cap) = super::chrome_shortcuts::cancel_w10_on_blur(state);
    let ed_cap = handle_pointer_cancel_or_blur(state, &mut bridge.editor);
    let term_cap = clear_terminal_drag(state, bridge);
    *capture = if [w10_cap, ed_cap, term_cap].contains(&CaptureRequest::Release) { CaptureRequest::Release } else { CaptureRequest::Keep };
    let base = super::handle_platform_event_without_w9(state, event);
    base || w10_rebuild || *capture != CaptureRequest::Keep
}

fn handle_key_event(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    event: &PlatformEvent,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    bridge.editor.reset_click_streak();
    if state.shell.active_input == ActiveInput::Terminal
        && !super::has_blocking_overlay(state)
        && let Some(handled) = handle_terminal_chord(state, virtual_key, modifiers)
    {
        handled
    } else {
        super::handle_platform_event_without_w9(state, event)
    }
}

/// Routes primary pointer down into terminal drag-select or editor caret/word/line select.
fn handle_primary_down(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    now_ms: u64,
    position: Point<Px>,
    capture: &mut CaptureRequest,
) -> bool {
    if let Some((row_idx, col, visible_rows)) = resolve_terminal_hit(state, ctx, position) {
        state.shell.active_input = ActiveInput::Terminal;
        bridge.terminal_dragging = true;
        bridge.terminal_visible_rows = visible_rows;
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            *capture = c.terminal_slot_mut().begin_selection_drag(row_idx, col, visible_rows);
        }
        return true;
    }
    if editor_owns_input(state) {
        if let Some(sb_cap) = scrollbar::handle_scrollbar_down(state, &mut bridge.editor, ctx, position) {
            *capture = sb_cap;
            return true;
        }
        let visible = visible_editor_line_numbers(state);
        let target = resolve_pointer_target(ctx, position, &visible);
        if !matches!(target, super::editor::EditorPointerTarget::Outside) {
            let p7_mods = session::PointerModKeys { shift: bridge.shift_held, ctrl: bridge.ctrl_held, alt: bridge.alt_held };
            if let Some(c) = session::try_p7_primary_down(state, &mut bridge.editor, now_ms, position, p7_mods, target) {
                *capture = c;
                return true;
            }
            let mods = kode_editor::selection_gesture::PointerGestureModifiers { shift: bridge.shift_held, alt: bridge.alt_held };
            *capture = handle_pointer_down_with_mods(state, &mut bridge.editor, now_ms, position, mods, target);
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
            *capture = controller.terminal_slot_mut().update_selection_drag(row_idx, col, visible_rows);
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
        let (row_idx, col, visible_rows) = resolve_terminal_hit(state, ctx, position)
            .unwrap_or((0, 0, bridge.terminal_visible_rows));
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            *capture = c.terminal_slot_mut().end_selection_drag(row_idx, col, visible_rows);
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
    if bridge.shift_held && delta_y != 0.0 { return super::editor::handle_horizontal_wheel(state, delta_y); }
    if delta_x != 0.0 && super::editor::handle_horizontal_wheel(state, delta_x) { return true; }
    if let Some(changed) = session::try_smooth_editor_wheel(state, &mut bridge.editor, ctx, delta_y, now_ms) {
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
            let (col, max_rows) = state.controller.try_borrow().ok().map_or(
                (
                    ((pt.x.0 - row_bounds.origin.x.0).max(0.0) / TERMINAL_CELL_WIDTH_FALLBACK_PX)
                        .floor() as usize,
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
                            (rel_x / TERMINAL_CELL_WIDTH_FALLBACK_PX).floor() as usize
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
fn rect_contains(rect: Rect<Px>, pt: Point<Px>) -> bool {
    pt.x.0 >= rect.origin.x.0
        && pt.x.0 < rect.origin.x.0 + rect.size.width.0
        && pt.y.0 >= rect.origin.y.0
        && pt.y.0 < rect.origin.y.0 + rect.size.height.0
}

/// Handles `Ctrl+Shift+C/V/K` terminal chords while keeping `Ctrl+L` routed to the shell.
fn handle_terminal_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    let diff = super::diff_toolbar_active(state);
    if !state
        .shell
        .is_panel_effectively_visible(PanelId::Terminal, diff)
    {
        return None;
    }
    let outcome = {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        super::terminal::handle_terminal_key(controller.terminal_slot_mut(), virtual_key, modifiers)
    };
    match outcome {
        super::terminal::TerminalKeyOutcome::Unhandled => None,
        super::terminal::TerminalKeyOutcome::SentBytes
        | super::terminal::TerminalKeyOutcome::ClearedScrollback => Some(true),
        super::terminal::TerminalKeyOutcome::Copy(Some(text)) => {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            Some(true)
        }
        super::terminal::TerminalKeyOutcome::Copy(None) => Some(true),
        super::terminal::TerminalKeyOutcome::PasteRequest => {
            if state.window_id.is_defined() {
                state
                    .pending_commands
                    .push(PlatformCommand::RequestClipboardText {
                        window: state.window_id,
                    });
            }
            Some(true)
        }
    }
}

/// Dispatches text input with live IME state so bracket auto-close/skip-over never fires in IME.
fn handle_text_with_ime(state: &mut WorkbenchState, text: &str, ime_composing: bool) -> bool {
    if state.shell.active_input == ActiveInput::Editor
        && !super::has_blocking_overlay(state)
        && state.shell.new_entry_prompt.is_none()
        && editor_owns_input(state)
    {
        if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
            && super::filter::is_suppressed_chord_text(text, suppressed)
        {
            return true;
        }
        if super::filter::is_single_control_char(text) {
            return false;
        }
        let filtered = super::filter::normalize_multiline_text(text);
        if filtered.is_empty() {
            return false;
        }
        return super::editor::handle_editor_text_char(state, &filtered, ime_composing);
    }
    super::handle_platform_event_without_w9(
        state,
        &PlatformEvent::TextInput {
            window: state.window_id,
            text: text.to_string(),
        },
    )
}

/// Computes and queues `SetImeCursorArea` using grapheme-exact slice byte offsets.
fn sync_ime_cursor_area(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    window: WindowId,
    last_ime_area: &mut Option<Rect<Px>>,
) {
    if !editor_owns_input(state) || !window.is_defined() {
        return;
    }
    let Some((line_number, cursor_in_slice)) = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_cursor_line_and_slice_byte())
    else {
        return;
    };
    let Some(area) = compute_ime_cursor_area(ctx, line_number, cursor_in_slice) else {
        return;
    };
    let changed = last_ime_area.is_none_or(|prev| {
        (prev.origin.x.0 - area.origin.x.0).abs() > 0.5
            || (prev.origin.y.0 - area.origin.y.0).abs() > 0.5
            || (prev.size.width.0 - area.size.width.0).abs() > 0.5
            || (prev.size.height.0 - area.size.height.0).abs() > 0.5
    });
    if changed {
        *last_ime_area = Some(area);
        state
            .pending_commands
            .push(PlatformCommand::SetImeCursorArea { window, area });
    }
}

/// Collects the currently visible 1-based physical line numbers for pointer hit resolution.
fn visible_editor_line_numbers(state: &WorkbenchState) -> Vec<u64> {
    let Ok(controller) = state.controller.try_borrow() else {
        return Vec::new();
    };
    let view_state = controller.active_view_state();
    let total = controller.active_line_count();
    let start = view_state.scroll_line.min(total.saturating_sub(1));
    let max_lines = controller.visible_lines_count().max(1);
    (start..total.min(start.saturating_add(max_lines)))
        .map(|idx| idx.saturating_add(1))
        .collect()
}

#[cfg(test)]
#[path = "tests_wp_p5.rs"]
mod tests_wp_p5;
