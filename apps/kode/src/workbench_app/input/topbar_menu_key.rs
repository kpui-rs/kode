// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard traversal for the expanded topbar menu bar.

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::TopLevelMenu;

const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const MOD_CONTROL: u16 = 2;
const MOD_ALT: u16 = 4;
const MOD_META: u16 = 8;

/// Moves the expanded menu selection with Left/Right and wraps across all seven menus.
pub(super) fn handle_menu_bar_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    if !state.shell.menu_bar.expanded
        || modifiers & (MOD_CONTROL | MOD_ALT | MOD_META) != 0
        || !matches!(virtual_key, VK_LEFT | VK_RIGHT)
    {
        return false;
    }
    let current = TopLevelMenu::from_index(state.shell.menu_bar.active_menu_index)
        .unwrap_or(TopLevelMenu::File)
        .index() as i32;
    let delta = if virtual_key == VK_LEFT { -1 } else { 1 };
    let count = TopLevelMenu::ALL.len() as i32;
    let next = (current + delta + count) % count;
    state.shell.menu_bar.select(next as u8);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_right_wrap_across_all_seven_menus_without_closing() {
        let controller = crate::workbench_app::KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or_else(|error| panic!("controller init failed: {error}"));
        let mut state = WorkbenchState::new(
            std::rc::Rc::new(std::cell::RefCell::new(controller)),
            kpui::types::WindowId::INVALID,
        );
        state.shell.menu_bar.toggle();
        assert!(handle_menu_bar_key(&mut state, VK_LEFT, 0));
        assert_eq!(
            state.shell.menu_bar.active_menu_index,
            TopLevelMenu::Help.index()
        );
        assert!(state.shell.menu_bar.expanded);
        assert!(handle_menu_bar_key(&mut state, VK_RIGHT, 0));
        assert_eq!(
            state.shell.menu_bar.active_menu_index,
            TopLevelMenu::File.index()
        );
        assert!(!handle_menu_bar_key(&mut state, VK_RIGHT, MOD_CONTROL));
    }
}
