// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard routing for terminal close/paste confirmation modals, inline tab rename, and find bar.

use kpui::platform::PlatformCommand;

use crate::workbench_app::messages::WorkbenchState;

const VK_A: u32 = 0x41;
const VK_V: u32 = 0x56;
const VK_DELETE: u32 = 0x2E;
const VK_HOME: u32 = 0x24;
const VK_END: u32 = 0x23;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_SPACE: u32 = 0x20;

/// Handles keyboard input for close-confirm modal, paste-confirm modal, and inline tab rename.
pub(super) fn handle_terminal_modal_or_rename_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
) -> Option<bool> {
    let mut controller = state.controller.try_borrow_mut().ok()?;
    let slot = controller.terminal_slot_mut();
    if slot.pending_close().is_some() {
        if virtual_key == super::super::VK_RETURN && exact == 0 {
            let _ = slot.confirm_pending_close();
            return Some(true);
        }
        if virtual_key == super::super::VK_ESCAPE && exact == 0 {
            let _ = slot.cancel_pending_close();
            return Some(true);
        }
        return Some(true);
    }
    if slot.pending_paste().is_some() {
        if virtual_key == super::super::VK_RETURN && exact == 0 {
            let _ = slot.confirm_pending_paste();
            return Some(true);
        }
        if virtual_key == super::super::VK_ESCAPE && exact == 0 {
            let _ = slot.cancel_pending_paste();
            return Some(true);
        }
        if virtual_key == VK_SPACE && exact == 0 {
            let _ = slot.toggle_pending_paste_suppress();
            return Some(true);
        }
        return Some(true);
    }
    if slot.rename_state().is_some() {
        return Some(match (exact, virtual_key) {
            (0, super::super::VK_ESCAPE) => slot.cancel_rename(),
            (0, super::super::VK_RETURN) => slot.commit_rename().is_some(),
            (0, super::super::VK_BACK) => {
                let _ = slot.rename_backspace();
                true
            }
            (0, VK_DELETE) => {
                let _ = slot.rename_delete();
                true
            }
            (0, VK_LEFT) => slot.rename_move_left(),
            (0, VK_RIGHT) => slot.rename_move_right(),
            (0, VK_HOME) => slot.rename_move_home(),
            (0, VK_END) => slot.rename_move_end(),
            (super::super::MOD_CONTROL, VK_A) => slot.rename_select_all(),
            _ => false,
        });
    }
    None
}

/// Handles navigation, cursor movement, deletion, and clipboard paste in the terminal find bar.
pub(super) fn handle_terminal_find_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
) -> Option<bool> {
    let mut controller = state.controller.try_borrow_mut().ok()?;
    let slot = controller.terminal_slot_mut();
    if !slot.is_find_open() {
        return None;
    }
    match (exact, virtual_key) {
        (0, super::super::VK_ESCAPE) => {
            slot.close_find();
            Some(true)
        }
        (0, super::super::VK_BACK) => {
            slot.pop_find_query();
            Some(true)
        }
        (0, VK_DELETE) => {
            slot.find_delete_forward();
            Some(true)
        }
        (0, VK_LEFT) => {
            slot.find_move_cursor_left();
            Some(true)
        }
        (0, VK_RIGHT) => {
            slot.find_move_cursor_right();
            Some(true)
        }
        (0, VK_HOME) => {
            slot.find_move_cursor_home();
            Some(true)
        }
        (0, VK_END) => {
            slot.find_move_cursor_end();
            Some(true)
        }
        (0, super::super::VK_RETURN) => {
            let _ = slot.find_next_match();
            Some(true)
        }
        (super::super::MOD_SHIFT, super::super::VK_RETURN) => {
            let _ = slot.find_prev_match();
            Some(true)
        }
        (super::super::MOD_CONTROL, VK_V) => {
            if state.window_id.is_defined() {
                state
                    .pending_commands
                    .push(PlatformCommand::RequestClipboardText {
                        window: state.window_id,
                    });
            }
            Some(true)
        }
        _ => None,
    }
}
