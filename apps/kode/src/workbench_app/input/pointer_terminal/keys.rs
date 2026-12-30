// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard routing for terminal close/paste confirmation modals, inline tab rename, and find bar.

use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px};

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const VK_TAB: u32 = 0x09;
const VK_A: u32 = 0x41;
const VK_V: u32 = 0x56;
const VK_DELETE: u32 = 0x2E;
const VK_HOME: u32 = 0x24;
const VK_END: u32 = 0x23;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_SPACE: u32 = 0x20;
const VK_F3: u32 = 0x72;

/// Handles keyboard input for close-confirm modal, paste-confirm modal, and inline tab rename.
pub(super) fn handle_terminal_modal_or_rename_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
) -> Option<bool> {
    let mut controller = state.controller.try_borrow_mut().ok()?;
    let slot = controller.terminal_slot_mut();
    if let Some(pending) = slot.pending_close() {
        let focus_cancel = pending.focus_cancel;
        if virtual_key == super::super::VK_RETURN && exact == 0 {
            if focus_cancel {
                let _ = slot.cancel_pending_close();
            } else {
                let _ = slot.confirm_pending_close();
            }
            return Some(true);
        }
        if virtual_key == super::super::VK_ESCAPE && exact == 0 {
            let _ = slot.cancel_pending_close();
            return Some(true);
        }
        if matches!(virtual_key, VK_TAB | VK_LEFT | VK_RIGHT) {
            let _ = slot.toggle_pending_close_focus();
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
            _ => true,
        });
    }
    if slot.is_menu_open() && virtual_key == super::super::VK_ESCAPE && exact == 0 {
        slot.set_menu_open(false);
        return Some(true);
    }
    if slot.is_profile_menu_open() && virtual_key == super::super::VK_ESCAPE && exact == 0 {
        let _ = slot.close_profile_menu();
        return Some(true);
    }
    None
}

/// Cancels active inline terminal tab rename when a primary click lands outside the renaming chip.
pub(in crate::workbench_app::input) fn cancel_rename_if_outside(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) -> bool {
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let slot = controller.terminal_slot_mut();
    let Some(rename) = slot.rename_state() else {
        return false;
    };
    let chip_key = NodeKey::from_str("kode/bottom")
        .child(2)
        .child(6)
        .child(100 + rename.session_id.raw());
    let inside = ctx
        .node_bounds(LocalNodeKey::semantic(chip_key))
        .is_some_and(|rect| super::point_in_rect(pt, rect));
    if inside {
        return false;
    }
    slot.cancel_rename()
}

/// Stores the right-click viewport position when secondary-clicking inside the terminal canvas.
pub(in crate::workbench_app::input) fn record_terminal_secondary_anchor(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) {
    let root_key = NodeKey::from_str("kode/terminal/root");
    let inside = ctx
        .node_bounds(LocalNodeKey::semantic(root_key))
        .is_some_and(|rect| super::point_in_rect(pt, rect));
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let anchor = inside.then_some((pt.x.0, pt.y.0));
        controller.terminal_slot_mut().set_menu_anchor(anchor);
    }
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
            drop(controller);
            state.shell.active_input = ActiveInput::Terminal;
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
        (0, super::super::VK_RETURN)
        | (0, VK_F3)
        | (0, super::super::VK_DOWN) => {
            let _ = slot.find_next_match();
            Some(true)
        }
        (super::super::MOD_SHIFT, super::super::VK_RETURN)
        | (super::super::MOD_SHIFT, VK_F3)
        | (0, super::super::VK_UP) => {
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

#[cfg(test)]
mod tests {
    use super::*;
    use kode_terminal::TerminalConfirmClose;
    use kode_terminal::driver::TerminalTransport;

    #[test]
    fn pending_close_modal_defaults_focus_and_enter_to_cancel() {
        let mut dir = std::env::temp_dir().join(format!(
            "kode-term-close-default-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::create_dir_all(&dir);
        let session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            crate::workbench_app::shell_state::SettingsState::default(),
            kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
                Px(1280.0),
                Px(820.0),
            )),
            &dir,
            kpui::prelude::WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime failed: {e}"));
        let mut state = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .clone();
        let term_id = {
            let mut controller = state.controller.borrow_mut();
            let slot = controller.terminal_slot_mut();
            slot.set_confirm_close(TerminalConfirmClose::Always);
            let id = slot
                .open(TerminalTransport::LoopbackForTests)
                .unwrap_or_else(|e| panic!("open failed: {e}"));
            assert!(!slot.request_close_session(id));
            assert_eq!(slot.pending_close().map(|p| p.focus_cancel), Some(true));
            id
        };
        use crate::workbench_app::input::VK_RETURN;
        // Default Enter must cancel and keep the terminal session open.
        assert_eq!(
            handle_terminal_modal_or_rename_key(&mut state, VK_RETURN, 0),
            Some(true)
        );
        {
            let mut controller = state.controller.borrow_mut();
            let slot = controller.terminal_slot_mut();
            assert!(slot.pending_close().is_none());
            assert!(slot.has_session(term_id));
            // Re-open, toggle focus from Cancel -> Close with Tab, then Enter closes it.
            assert!(!slot.request_close_session(term_id));
        }
        assert_eq!(handle_terminal_modal_or_rename_key(&mut state, VK_TAB, 0), Some(true));
        assert_eq!(
            state
                .controller
                .borrow()
                .terminal_slot()
                .pending_close()
                .map(|p| p.focus_cancel),
            Some(false)
        );
        assert_eq!(
            handle_terminal_modal_or_rename_key(&mut state, VK_RETURN, 0),
            Some(true)
        );
        assert!(
            state
                .controller
                .borrow()
                .terminal_slot()
                .pending_close()
                .is_none()
        );
        dir.push("done");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap_or(&dir));
    }

    #[test]
    fn escape_dismisses_open_profile_picker_without_leaking_to_pty() {
        let mut dir = std::env::temp_dir().join(format!(
            "kode-term-profile-esc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::create_dir_all(&dir);
        let session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            crate::workbench_app::shell_state::SettingsState::default(),
            kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
                Px(1280.0),
                Px(820.0),
            )),
            &dir,
            kpui::prelude::WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime failed: {e}"));
        let mut state = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .clone();
        {
            let mut controller = state.controller.borrow_mut();
            let slot = controller.terminal_slot_mut();
            slot.toggle_profile_menu();
            assert!(slot.is_profile_menu_open());
        }
        assert_eq!(
            handle_terminal_modal_or_rename_key(&mut state, crate::workbench_app::input::VK_ESCAPE, 0),
            Some(true)
        );
        assert!(
            !state
                .controller
                .borrow()
                .terminal_slot()
                .is_profile_menu_open()
        );
        // When already closed, Escape must fall through to find/PTY handling.
        assert_eq!(
            handle_terminal_modal_or_rename_key(&mut state, crate::workbench_app::input::VK_ESCAPE, 0),
            None
        );
        dir.push("done");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap_or(&dir));
    }
}
