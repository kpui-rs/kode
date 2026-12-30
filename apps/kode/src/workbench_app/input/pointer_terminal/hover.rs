// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal `Ctrl+Hover` clickable link tracking, underline activation, and pointer cursor sync.

use kpui::platform::{PlatformCommand, PlatformEvent, PointerButton};
use kpui::prelude::{CursorIcon, EventCtx, LocalNodeKey, Point, Px};

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::terminal::links::HoveredTerminalLink;

use super::{
    TERMINAL_GRID_KEY, TERMINAL_PANE_KEY_BASE, TERMINAL_ROW_KEY_BASE, resolve_terminal_hit,
    terminal_col_to_byte,
};

const VK_CONTROL: u32 = 0x11;
const VK_LCONTROL: u32 = 0xA2;
const VK_RCONTROL: u32 = 0xA3;

/// Updates or clears terminal `Ctrl+Hover` link highlight and pointer cursor for `event`.
pub(in crate::workbench_app::input) fn sync_hover_for_event(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    event: &PlatformEvent,
    ctrl_held: bool,
) -> bool {
    match event {
        PlatformEvent::PointerMoved { position, .. } => {
            if ctrl_held {
                update_hover_at(state, ctx, *position)
            } else {
                clear_hover(state)
            }
        }
        PlatformEvent::KeyInput {
            virtual_key: VK_CONTROL | VK_LCONTROL | VK_RCONTROL,
            pressed,
            ..
        } => {
            if *pressed {
                state
                    .shell
                    .w6
                    .last_pointer_pos
                    .is_some_and(|pos| update_hover_at(state, ctx, pos))
            } else {
                clear_hover(state)
            }
        }
        PlatformEvent::PointerLeft { .. }
        | PlatformEvent::Focused { focused: false, .. }
        | PlatformEvent::PointerWheel { .. }
        | PlatformEvent::PointerCaptureLost { .. } => clear_hover(state),
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: true,
            ..
        } if !ctrl_held => clear_hover(state),
        _ => false,
    }
}

/// Resolves any valid clickable link under `pt` across single or split terminal panes.
fn update_hover_at(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) -> bool {
    let Some((row_idx, fallback_col, visible_rows)) = resolve_terminal_hit(state, ctx, pt) else {
        return clear_hover(state);
    };
    let next = resolve_hover_span(state, ctx, pt, row_idx, fallback_col, visible_rows);
    apply_hover_state(state, next)
}

/// Maps a hit-tested terminal cell to a validated `HoveredTerminalLink`, if any.
fn resolve_hover_span(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_idx: usize,
    fallback_col: usize,
    visible_rows: usize,
) -> Option<HoveredTerminalLink> {
    let controller = state.controller.try_borrow().ok()?;
    let slot = controller.terminal_slot();
    let screen = slot.screen_view(visible_rows);
    let (target_id, row_key, line) = if screen.split_panes.len() >= 2 {
        let pending = slot.pending_hit_pane();
        let (pane_idx, pane) = screen
            .split_panes
            .iter()
            .enumerate()
            .find(|(_, p)| Some(p.id) == pending)
            .or_else(|| {
                screen
                    .split_panes
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p.active)
            })?;
        let rk = TERMINAL_GRID_KEY
            .child(TERMINAL_PANE_KEY_BASE + pane_idx as u64)
            .child(TERMINAL_ROW_KEY_BASE + row_idx as u64);
        let txt = pane.lines.get(row_idx).map_or("", String::as_str);
        (pane.id, rk, txt)
    } else {
        let active_id = slot
            .active_session_raw()
            .map(kode_terminal::TerminalSessionId::new)?;
        let rk = TERMINAL_GRID_KEY.child(TERMINAL_ROW_KEY_BASE + row_idx as u64);
        let txt = screen.lines.get(row_idx).map_or("", String::as_str);
        (active_id, rk, txt)
    };
    let byte_offset = ctx
        .text_hit_test(LocalNodeKey::semantic(row_key.child(2)), pt)
        .map_or_else(
            || terminal_col_to_byte(line, fallback_col),
            |caret| caret.byte_offset(),
        );
    slot.detect_hover_link_at_session(target_id, row_idx, byte_offset, visible_rows)
}

/// Clears any active terminal link hover highlight and restores the default cursor.
fn clear_hover(state: &mut WorkbenchState) -> bool {
    apply_hover_state(state, None)
}

/// Stores `next` on `TerminalSlot` and emits `SetCursor` only on state transitions.
pub(super) fn apply_hover_state(
    state: &mut WorkbenchState,
    next: Option<HoveredTerminalLink>,
) -> bool {
    let changed = state
        .controller
        .try_borrow_mut()
        .is_ok_and(|mut c| c.terminal_slot_mut().set_hovered_link(next));
    if !changed {
        return false;
    }
    let cursor = if next.is_some() {
        CursorIcon::Pointer
    } else {
        CursorIcon::Default
    };
    state.pending_commands.push(PlatformCommand::SetCursor {
        window: state.window_id,
        cursor,
    });
    true
}
