// @author kongweiguang

//! Keyboard and text routing for the Branch popup filter and inline new-branch input.

use crate::workbench_app::controller::git_commit::reduce_git_commit_message;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, PopupKind};

const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;

/// Handles Escape, Backspace, and Enter while `PopupKind::Branch` is active.
pub(super) fn handle_branch_popup_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    if state.shell.open_popup != Some(PopupKind::Branch) {
        return false;
    }
    match virtual_key {
        VK_ESCAPE => {
            if state.shell.new_branch_open {
                state.shell.new_branch_open = false;
                state.shell.new_branch_error = None;
                state.shell.active_input = ActiveInput::BranchFilter;
            } else {
                state.shell.close_popup();
            }
            true
        }
        VK_BACK => match state.shell.active_input {
            ActiveInput::NewBranch => {
                state.shell.new_branch_error = None;
                state.shell.new_branch_name.pop().is_some()
            }
            _ => state.shell.branch_filter.pop().is_some(),
        },
        VK_RETURN if state.shell.new_branch_open => {
            let _ = reduce_git_commit_message(state, WorkbenchMsg::ConfirmNewBranch);
            true
        }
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
            state.shell.branch_filter.push_str(&filtered);
        }
    }
    true
}

/// Dispatches `Ctrl+T` (update project), `Ctrl+K` (open commit), and `Ctrl+Shift+K` (push).
pub(super) fn handle_git_shortcut(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
    mod_control: u16,
    mod_shift: u16,
) -> bool {
    const VK_K: u32 = 0x4B;
    const VK_T: u32 = 0x54;
    if exact_mods == mod_control && virtual_key == VK_K {
        state.shell.suppress_ctrl_char = Some('k');
        let _ = reduce_git_commit_message(state, WorkbenchMsg::CommitRefresh);
        state.shell.close_popup();
        state
            .shell
            .activate_panel(crate::workbench_app::shell_state::PanelId::Commit);
        state.shell.active_input = ActiveInput::Commit;
        return true;
    }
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
