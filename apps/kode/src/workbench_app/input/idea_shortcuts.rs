// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical `IntelliJ` IDEA default Windows workbench shortcuts (`kode/10` section 4.4).

use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_ESCAPE};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

const VK_0: u32 = 0x30;
const VK_1: u32 = 0x31;
const VK_6: u32 = 0x36;
const VK_7: u32 = 0x37;
const VK_9: u32 = 0x39;
const VK_F: u32 = 0x46;
const VK_H: u32 = 0x48;
const VK_J: u32 = 0x4A;
const VK_K: u32 = 0x4B;
const VK_R: u32 = 0x52;
const VK_S: u32 = 0x53;
const VK_F12: u32 = 0x7B;

/// Routes both Settings chords through the same session lifecycle as menu actions.
pub(super) fn handle_settings_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    let matches = (virtual_key == super::VK_OEM_COMMA && exact == MOD_CONTROL)
        || (virtual_key == VK_S && exact == (MOD_CONTROL | MOD_ALT));
    if !matches
        || state.ime_composing
        || super::has_pending_close(state)
        || (!state.shell.settings_open && super::has_blocking_overlay(state))
    {
        return false;
    }
    state.shell.suppress_ctrl_char = Some(if virtual_key == VK_S { 's' } else { ',' });
    if state.shell.settings_open {
        crate::workbench_app::messages::settings_h3::settings_draft::cancel(state);
    } else {
        crate::workbench_app::messages::settings_h3::settings_draft::open(state);
    }
    true
}

/// Dispatches global `IntelliJ` IDEA shortcuts (`Alt+1/0/9/6/7/F12`, `Ctrl+Alt+S`, `Ctrl+Shift+F/R`,
/// `Ctrl+K`, `Ctrl+F4`, `Ctrl+E`, `Alt+J`, `Shift+Esc`, `Ctrl+Shift+F12`).
///
/// Passive Notice toasts never block these shortcuts.
pub(super) fn try_handle_idea_shortcut(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if exact == MOD_ALT {
        return handle_alt_tool_shortcut(state, virtual_key);
    }
    if exact == (MOD_CONTROL | MOD_SHIFT) {
        return handle_ctrl_shift_shortcut(state, virtual_key);
    }
    if exact == MOD_SHIFT && virtual_key == VK_ESCAPE {
        return Some(hide_active_tool_window(state));
    }
    if exact == MOD_CONTROL {
        return handle_ctrl_idea_shortcut(state, virtual_key);
    }
    None
}

fn handle_alt_tool_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_1 => Some(toggle_left_panel(state, PanelId::Project)),
        VK_0 => Some(toggle_left_panel(state, PanelId::Commit)),
        VK_9 => Some(toggle_bottom_panel(state, PanelId::Git)),
        VK_6 => Some(toggle_bottom_panel(state, PanelId::Problems)),
        VK_7 => Some(toggle_right_panel(state, PanelId::Outline)),
        VK_F12 => Some(toggle_bottom_panel(state, PanelId::Terminal)),
        VK_J if super::filter::editor_owns_input(state) => {
            let extra_c = state.shell.w6.editor_extra_carets.clone();
            let extra_s = state.shell.w6.editor_extra_selections.clone();
            let res = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "editor busy".to_string())
                .and_then(|mut c| {
                    c.ensure_active_selection_set(&extra_c, &extra_s);
                    c.add_next_occurrence_mc_tuple()
                });
            match res {
                Ok((_, proj)) => {
                    super::editor::edit_entry::sync_mc_projection(state, proj);
                }
                Err(error) => {
                    state.shell.notice = Some(error);
                }
            }
            Some(true)
        }
        _ => None,
    }
}

fn handle_ctrl_shift_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_F => {
            state.shell.suppress_ctrl_char = Some('f');
            open_find_in_files_modal(state, false);
            Some(true)
        }
        VK_R | VK_H => {
            state.shell.suppress_ctrl_char = Some(if virtual_key == VK_H { 'h' } else { 'r' });
            state.shell.w6.search_view.replace.expanded = true;
            open_find_in_files_modal(state, true);
            Some(true)
        }
        VK_F12 => {
            // Hide or restore all tool windows so editor maximizes cleanly.
            let any_open =
                state.shell.left.open || state.shell.right.open || state.shell.bottom.open;
            if any_open {
                state.shell.left.open = false;
                state.shell.right.open = false;
                state.shell.bottom.open = false;
            } else {
                state.shell.left.open = true;
                state.shell.right.open = true;
                state.shell.bottom.open = true;
            }
            state.shell.reconcile_active_input();
            Some(true)
        }
        _ => None,
    }
}

/// Opens only the floating Find/Replace in Files modal without disturbing the left sidebar dock.
fn open_find_in_files_modal(state: &mut WorkbenchState, replace_mode: bool) {
    use crate::search_panel::modal_state::SearchModalField;
    state.shell.w6.find_in_files_open = true;
    state.shell.w6.find_in_files_replace = replace_mode;
    let modal = &mut state.shell.w6.search_view.modal;
    modal.focused_field = SearchModalField::Query;
    modal.query_input.sync_from_external(&state.shell.search_query);
    state.shell.active_input = ActiveInput::Search;
}

fn handle_ctrl_idea_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_K => {
            state.shell.suppress_ctrl_char = Some('k');
            Some(toggle_left_panel(state, PanelId::Commit))
        }
        _ => None,
    }
}

fn toggle_left_panel(state: &mut WorkbenchState, panel: PanelId) -> bool {
    super::focus::toggle_panel_focus_rule(state, panel);
    true
}

fn toggle_bottom_panel(state: &mut WorkbenchState, panel: PanelId) -> bool {
    super::focus::toggle_panel_focus_rule(state, panel);
    true
}

fn toggle_right_panel(state: &mut WorkbenchState, panel: PanelId) -> bool {
    super::focus::toggle_panel_focus_rule(state, panel);
    true
}

fn hide_active_tool_window(state: &mut WorkbenchState) -> bool {
    match state.shell.active_input {
        ActiveInput::Terminal => {
            if let Ok(c) = state.controller.try_borrow() {
                c.detach_terminal_view();
            }
            state.shell.bottom.open = false;
        }
        ActiveInput::Search | ActiveInput::Commit => {
            state.shell.left.open = false;
        }
        ActiveInput::GitLogFilter => {
            state.shell.bottom.open = false;
        }
        _ if state.shell.right.open => {
            state.shell.right.open = false;
        }
        _ => return false,
    }
    state.shell.reconcile_active_input();
    true
}
