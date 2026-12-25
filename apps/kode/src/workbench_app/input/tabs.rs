// @author kongweiguang
#![deny(unsafe_code)]

//! `IntelliJ` IDEA Windows tab keybindings (`Ctrl+F4`, `Ctrl+Tab` MRU, `Alt+Left/Right`, `Ctrl+Alt+Left/Right`).

use kode_core::services::ViewId;

use super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::ActiveInput;

pub(super) const VK_CONTROL: u32 = 0x11;
const VK_F4: u32 = 0x73;
const VK_F6: u32 = 0x75;
const VK_E: u32 = 0x45;

/// Handles tab-bar key-up events (commits `Ctrl+Tab` MRU overlay on `Ctrl` release).
pub(super) fn handle_tab_key_up(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    if virtual_key == VK_CONTROL && state.shell.w6.tabs_ui.mru_overlay_open {
        return Some(commit_mru_selection(state));
    }
    None
}

/// Handles IDEA Windows tab shortcuts while leaving `Ctrl+W` free for Extend Selection.
pub(super) fn handle_tab_key_down(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    // Inline Shift+F6 rename input owns Enter/Escape when active.
    if state.shell.w6.tabs_ui.rename.is_some() {
        return match virtual_key {
            VK_ESCAPE => {
                state.shell.w6.tabs_ui.rename = None;
                Some(true)
            }
            VK_RETURN => {
                state.shell.w6.tabs_ui.rename = None;
                Some(true)
            }
            _ => None,
        };
    }

    // Active MRU switcher overlay intercepts Tab / Enter / Escape without mutating MRU order.
    if state.shell.w6.tabs_ui.mru_overlay_open {
        match virtual_key {
            VK_ESCAPE => {
                state.shell.w6.tabs_ui.cancel_mru_overlay();
                return Some(true);
            }
            VK_RETURN => return Some(commit_mru_selection(state)),
            VK_TAB if exact_mods == MOD_CONTROL || exact_mods == (MOD_CONTROL | MOD_SHIFT) => {
                let reverse = (exact_mods & MOD_SHIFT) != 0;
                return Some(step_mru_overlay(state, reverse));
            }
            _ => {}
        }
    }

    // Ctrl+Tab / Ctrl+Shift+Tab: open MRU tab switcher overlay.
    if virtual_key == VK_TAB
        && (exact_mods == MOD_CONTROL || exact_mods == (MOD_CONTROL | MOD_SHIFT))
    {
        let reverse = (exact_mods & MOD_SHIFT) != 0;
        return Some(step_mru_overlay(state, reverse));
    }

    // Ctrl+F4: close active tab (IDEA default; keeps Ctrl+W free for Extend Selection).
    if exact_mods == MOD_CONTROL && virtual_key == VK_F4 {
        return Some(close_active_tab(state));
    }

    // Alt+Left / Alt+Right: switch previous / next tab in the active pane.
    if exact_mods == MOD_ALT && (virtual_key == VK_LEFT || virtual_key == VK_RIGHT) {
        let forward = virtual_key == VK_RIGHT;
        return Some(cycle_adjacent_tab(state, forward));
    }

    // Ctrl+Alt+Left / Ctrl+Alt+Right: global NavigationHistory back / forward.
    if exact_mods == (MOD_CONTROL | MOD_ALT) && (virtual_key == VK_LEFT || virtual_key == VK_RIGHT)
    {
        return Some(navigate_history(state, virtual_key == VK_RIGHT));
    }

    // Ctrl+E: recent files Quick Open.
    if exact_mods == MOD_CONTROL && virtual_key == VK_E {
        state.shell.suppress_ctrl_char = Some('e');
        crate::workbench_app::messages::reduce_w8::open_quick_open(state, QuickOpenMode::Files);
        return Some(true);
    }

    // Shift+F6: begin inline rename on the active tab when invoked outside blocking modals.
    if exact_mods == MOD_SHIFT && virtual_key == VK_F6 && !super::has_blocking_overlay(state) {
        let target = state.controller.try_borrow().ok().and_then(|c| {
            let vid = c.active_view_id()?;
            let path = c.display_path_for_view(vid)?;
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
            Some((vid.raw(), name))
        });
        if let Some((raw, name)) = target {
            state.shell.w6.tabs_ui.rename =
                Some(crate::workbench_app::tabs_state::TabRenameState::begin(raw, &name));
            return Some(true);
        }
    }

    None
}

/// Handles middle-click close on a tab (ignored for pinned tabs).
#[allow(
    dead_code,
    reason = "Wired by EventCtx pointer dispatch when tab middle-clicks arrive"
)]
pub(crate) fn handle_middle_click_close(state: &mut WorkbenchState, view_id: ViewId) -> bool {
    if state.shell.w6.tabs_ui.is_pinned(view_id.raw()) {
        return false;
    }
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.close_view(view_id);
        return true;
    }
    false
}

/// Handles double-click on blank tab-bar space by opening a new untitled tab.
#[allow(
    dead_code,
    reason = "Wired by EventCtx pointer dispatch when double-clicking blank tab rail"
)]
pub(crate) fn handle_blank_tabbar_double_click(state: &mut WorkbenchState) -> bool {
    state.shell.active_input = ActiveInput::Editor;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.new_untitled();
        return true;
    }
    false
}

fn live_view_ids(state: &WorkbenchState) -> Vec<u64> {
    state
        .controller
        .try_borrow()
        .ok()
        .map(|c| {
            c.registry_view_ids()
                .into_iter()
                .map(ViewId::raw)
                .collect()
        })
        .unwrap_or_default()
}

fn step_mru_overlay(state: &mut WorkbenchState, reverse: bool) -> bool {
    let live = live_view_ids(state);
    if live.is_empty() {
        return false;
    }
    let _ = state.shell.w6.tabs_ui.step_mru_overlay(&live, reverse);
    true
}

fn commit_mru_selection(state: &mut WorkbenchState) -> bool {
    let Some(view_raw) = state.shell.w6.tabs_ui.commit_mru_overlay() else {
        return false;
    };
    state.shell.active_input = ActiveInput::Editor;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.activate_view(ViewId::new(view_raw));
    }
    true
}

fn close_active_tab(state: &mut WorkbenchState) -> bool {
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        if c.is_diff_toolbar_active() {
            c.git_log_mut().close_diff();
            c.sync_diff_active();
            return true;
        }
        if let Some(vid) = c.active_view_id() {
            let group = c
                .split_layout()
                .group_for_view(vid)
                .unwrap_or(crate::workbench_app::controller::split_groups::EditorGroupId::Primary);
            let _ = c.close_view_in_split_group(group, vid);
            return true;
        }
    }
    false
}

fn cycle_adjacent_tab(state: &mut WorkbenchState, forward: bool) -> bool {
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    let views = c.registry_view_ids();
    if views.len() <= 1 {
        return false;
    }
    let current = c
        .active_view_id()
        .and_then(|active| views.iter().position(|&v| v == active))
        .unwrap_or(0);
    let next_idx = if forward {
        (current + 1) % views.len()
    } else {
        (current + views.len() - 1) % views.len()
    };
    let _ = c.activate_view(views[next_idx]);
    state
        .shell
        .w6
        .tabs_ui
        .mru
        .commit_active(kpui::types::ScopeId::from_raw(views[next_idx].raw() + 1));
    true
}

fn navigate_history(state: &mut WorkbenchState, forward: bool) -> bool {
    let current = state.controller.try_borrow().ok().and_then(|c| {
        let vid = c.active_view_id()?;
        let path = c.display_path_for_view(vid)?;
        let vs = c.active_view_state();
        Some((std::path::PathBuf::from(path), vs.scroll_line as u32, vs.scroll_col as u32))
    });
    let target = if forward {
        state.shell.w6.tabs_ui.nav_history.go_forward(current)
    } else {
        state.shell.w6.tabs_ui.nav_history.go_back(current)
    };
    let Some((path, line, col)) = target else {
        return false;
    };
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.open_file_at(&path.to_string_lossy(), u64::from(line) + 1, u64::from(col) + 1);
    }
    true
}
