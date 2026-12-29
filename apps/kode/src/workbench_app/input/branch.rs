// @author kongweiguang

//! Keyboard and text routing for the Branch popup filter and inline new-branch input.

use crate::workbench_app::controller::git_commit::reduce_git_commit_message;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, PopupKind};

const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_MENU: u32 = 0x12;

/// Keeps `branch_alt_held` synchronized with live `Alt` key state while the Branch popup is open.
pub(super) fn sync_branch_alt_state(
    state: &mut WorkbenchState,
    virtual_key: u32,
    pressed: bool,
    modifiers: u16,
    mod_alt: u16,
) -> bool {
    let next = if virtual_key == VK_MENU {
        pressed
    } else {
        modifiers & mod_alt != 0
    };
    let changed = state.shell.w6.branch_alt_held != next;
    state.shell.w6.branch_alt_held = next;
    changed && state.shell.open_popup == Some(PopupKind::Branch)
}

/// Handles Escape, Backspace, Enter, and scroll keys while `PopupKind::Branch` is active.
pub(super) fn handle_branch_popup_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    if state.shell.open_popup != Some(PopupKind::Branch) {
        return false;
    }
    match virtual_key {
        VK_ESCAPE => {
            if state.shell.branch_flow.prompt.is_some() {
                let _ = reduce_git_commit_message(state, WorkbenchMsg::CancelNewBranch);
            } else if state.shell.new_branch_open {
                state.shell.new_branch_open = false;
                state.shell.new_branch_error = None;
                state.shell.active_input = ActiveInput::BranchFilter;
            } else if !state.shell.branch_filter.is_empty() {
                // First Esc clears the live search so a mistyped filter never closes the popup;
                // a second, already-empty Esc then dismisses the whole overlay.
                state.shell.branch_filter.clear();
                state.shell.w6.branch_scroll_offset = 0;
                state.shell.w6.branch_popup_scroll = 0;
            } else {
                state.shell.w6.branch_alt_held = false;
                state.shell.w6.branch_scroll_offset = 0;
                state.shell.w6.branch_popup_scroll = 0;
                state.shell.close_popup();
            }
            true
        }
        VK_BACK => match state.shell.active_input {
            ActiveInput::NewBranch => {
                state.shell.new_branch_error = None;
                state.shell.new_branch_name.pop().is_some()
            }
            _ => {
                state.shell.w6.branch_scroll_offset = 0;
                state.shell.w6.branch_popup_scroll = 0;
                state.shell.branch_filter.pop().is_some()
            }
        },
        VK_UP => {
            let next = state.shell.w6.branch_scroll_offset.saturating_sub(1);
            set_branch_scroll(&mut state.shell, next);
            true
        }
        VK_DOWN => {
            let next = state.shell.w6.branch_scroll_offset.saturating_add(1);
            set_branch_scroll(&mut state.shell, next);
            true
        }
        VK_PRIOR => {
            let next = state.shell.w6.branch_scroll_offset.saturating_sub(10);
            set_branch_scroll(&mut state.shell, next);
            true
        }
        VK_NEXT => {
            let next = state.shell.w6.branch_scroll_offset.saturating_add(10);
            set_branch_scroll(&mut state.shell, next);
            true
        }
        VK_RETURN if state.shell.new_branch_open => {
            let _ = reduce_git_commit_message(state, WorkbenchMsg::ConfirmNewBranch);
            true
        }
        // Enter must never fall through to the Editor behind the popup; with no inline form open
        // it is consumed as an inert confirm until a row selection layer owns it.
        VK_RETURN => true,
        _ => false,
    }
}

/// Routes single-line text input into the Branch popup filter or inline new-branch field.
pub(super) fn handle_branch_popup_text(state: &mut WorkbenchState, text: &str) -> bool {
    if state.shell.open_popup != Some(PopupKind::Branch) {
        return false;
    }
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    match state.shell.active_input {
        ActiveInput::NewBranch => {
            state.shell.new_branch_error = None;
            state.shell.new_branch_name.push_str(&filtered);
        }
        _ => {
            state.shell.active_input = ActiveInput::BranchFilter;
            set_branch_scroll(&mut state.shell, 0);
            state.shell.branch_filter.push_str(&filtered);
        }
    }
    true
}

/// Synchronizes keyboard scroll offset with the emitted popup scroll position.
fn set_branch_scroll(shell: &mut crate::workbench_app::shell_state::ShellState, next: usize) {
    shell.w6.branch_scroll_offset = next;
    shell.w6.branch_popup_scroll = next;
}

/// Dispatches `Ctrl+T` (update project) and `Ctrl+Shift+K` (push); `Ctrl+K` is owned by keymap.
pub(super) fn handle_git_shortcut(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
    mod_control: u16,
    mod_shift: u16,
) -> bool {
    const VK_K: u32 = 0x4B;
    const VK_T: u32 = 0x54;
    if exact_mods == mod_control && virtual_key == VK_T {
        state.shell.suppress_ctrl_char = Some('t');
        if let Err(error) = reduce_git_commit_message(state, WorkbenchMsg::UpdateProject) {
            state.shell.notice = Some(error);
        }
        return true;
    }
    if exact_mods == (mod_control | mod_shift) && virtual_key == VK_K {
        state.shell.suppress_ctrl_char = Some('k');
        if let Err(error) = reduce_git_commit_message(state, WorkbenchMsg::PushCurrentBranch) {
            state.shell.notice = Some(error);
        }
        return true;
    }
    false
}
