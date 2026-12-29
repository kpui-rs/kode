// @author kongweiguang
#![deny(unsafe_code)]

//! Code Actions (`Ctrl+.`), Workspace Symbols (`Ctrl+T`), Signature Help, and popup keyboard nav.

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::git_log_lsp::W9Msg;

const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_END: u32 = 0x23;
const VK_HOME: u32 = 0x24;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_DELETE: u32 = 0x2E;
const VK_A: u32 = 0x41;
const MOD_CONTROL: u16 = 2;

/// Executes a selected code action's `workspace/executeCommand` payload when no edit is present.
#[allow(dead_code, reason = "Gate 3 1-line dispatch in messages/git_log_lsp/lsp_actions.rs")]
pub(crate) fn dispatch_code_action_command(state: &mut WorkbenchState, index: usize) -> bool {
    let Some(cmd) = state
        .lsp_bridge
        .intel()
        .code_actions
        .command_for(index)
        .cloned()
    else {
        return false;
    };
    let _ = super::async_aux::begin(
        state,
        crate::workbench_app::lsp::real_ops::async_aux::AuxRequest::ExecuteCommand(cmd),
    );
    true
}

/// Cycles Signature Help overloads on `Alt+Up` / `Alt+Down` while the card is open.
pub(super) fn handle_signature_cycle_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
) -> Option<bool> {
    if !state.lsp_bridge.signature_help().open {
        return None;
    }
    match virtual_key {
        VK_UP => Some(state.lsp_bridge.signature_help_mut().cycle_prev_overload()),
        VK_DOWN => Some(state.lsp_bridge.signature_help_mut().cycle_next_overload()),
        _ => None,
    }
}

/// Opens the live LSP Code Actions / Quick Fix popover at the cursor (`Ctrl+.` / `Alt+Enter`).
pub(crate) fn handle_code_actions(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('.');
    if let Err(error) = super::async_aux::begin(
        state,
        crate::workbench_app::lsp::real_ops::async_aux::AuxRequest::CodeActions,
    ) {
        state.shell.notice = Some(error);
    }
    true
}

/// Opens a workspace symbol picker and refreshes it asynchronously as the query changes.
pub(crate) fn handle_workspace_symbols(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('t');
    state.lsp_bridge.close_popups();
    state
        .lsp_bridge
        .intel_mut()
        .open_workspace_symbols(String::new(), Vec::new());
    refresh_workspace_symbols(state, "");
    true
}

/// Opens local signature help immediately and refreshes it from the server asynchronously.
pub(crate) fn handle_signature_help(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('p');
    let (sigs, active_param) = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| super::super::lsp_local::build_local_signature_help(&c))
        .unwrap_or_default();
    state.lsp_bridge.open_signature_help(sigs, active_param);
    let _ = super::async_aux::begin(
        state,
        crate::workbench_app::lsp::real_ops::async_aux::AuxRequest::Signature,
    );
    true
}

/// Handles navigation/confirm keys when Peek, Rename Preview, Code Actions, or Workspace Symbols is open.
pub(super) fn try_handle_popup_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if state.lsp_bridge.rename_preview().open {
        return handle_rename_key(state, virtual_key, exact_mods);
    }
    if exact_mods != 0 {
        return None;
    }
    if state.lsp_bridge.completion_is_open()
        && let Some(handled) = handle_completion_key(state, virtual_key)
    {
        return Some(handled);
    }
    if state.lsp_bridge.intel().workspace_symbols.open {
        return handle_ws_symbols_key(state, virtual_key);
    }
    if state.lsp_bridge.intel().code_actions.open {
        return handle_code_actions_key(state, virtual_key);
    }
    if state.lsp_bridge.peek().open {
        return handle_peek_key(state, virtual_key);
    }
    None
}

/// Handles typed text for the editable Rename Preview name and Workspace Symbols query.
pub(super) fn try_handle_popup_text(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    if text.is_empty() {
        return None;
    }
    if state.lsp_bridge.rename_preview().open {
        state.lsp_bridge.rename_preview_mut().insert_ident_text(text);
        return Some(true);
    }
    if state.lsp_bridge.intel().workspace_symbols.open {
        let mut changed = false;
        let query = {
            let ws = &mut state.lsp_bridge.intel_mut().workspace_symbols;
            for ch in text.chars() {
                if !ch.is_control() {
                    ws.query.push(ch);
                    changed = true;
                }
            }
            ws.query.clone()
        };
        if changed {
            refresh_workspace_symbols(state, &query);
        }
        return Some(true);
    }
    None
}

/// Handles completion popup selection and acceptance keys without mutating editor text.
pub(super) fn handle_completion_key(state: &mut WorkbenchState, vk: u32) -> Option<bool> {
    if !state.lsp_bridge.completion_is_open() {
        return None;
    }
    match vk {
        VK_UP => {
            state.lsp_bridge.select_completion_prev();
            Some(true)
        }
        VK_DOWN => {
            state.lsp_bridge.select_completion_next();
            Some(true)
        }
        VK_RETURN | VK_TAB => {
            let index = state.lsp_bridge.selected_completion_index();
            if let Err(err) = crate::workbench_app::messages::git_log_lsp::dispatch_w9_action(
                state,
                W9Msg::LspAcceptCompletion(index),
            ) {
                state.shell.notice = Some(err);
            }
            Some(true)
        }
        _ => None,
    }
}

fn handle_rename_key(state: &mut WorkbenchState, vk: u32, exact_mods: u16) -> Option<bool> {
    if exact_mods == MOD_CONTROL {
        if vk == VK_A {
            state.lsp_bridge.rename_preview_mut().select_all_text();
        }
        return Some(true);
    }
    if exact_mods != 0 {
        return Some(true);
    }
    match vk {
        VK_BACK => {
            state.lsp_bridge.rename_preview_mut().backspace();
            Some(true)
        }
        VK_DELETE => {
            state.lsp_bridge.rename_preview_mut().delete_forward();
            Some(true)
        }
        VK_HOME => {
            state.lsp_bridge.rename_preview_mut().move_home();
            Some(true)
        }
        VK_END => {
            state.lsp_bridge.rename_preview_mut().move_end();
            Some(true)
        }
        VK_LEFT => {
            state.lsp_bridge.rename_preview_mut().move_left();
            Some(true)
        }
        VK_RIGHT => {
            state.lsp_bridge.rename_preview_mut().move_right();
            Some(true)
        }
        VK_RETURN => {
            if let Err(err) = crate::workbench_app::messages::git_log_lsp::dispatch_w9_action(
                state,
                W9Msg::LspConfirmRename,
            ) {
                state.shell.notice = Some(err);
            }
            Some(true)
        }
        _ => Some(true),
    }
}

fn handle_ws_symbols_key(state: &mut WorkbenchState, vk: u32) -> Option<bool> {
    let len = state.lsp_bridge.intel().workspace_symbols.items.len();
    match vk {
        VK_BACK => {
            let query = {
                let ws = &mut state.lsp_bridge.intel_mut().workspace_symbols;
                ws.query.pop();
                ws.query.clone()
            };
            refresh_workspace_symbols(state, &query);
            Some(true)
        }
        VK_UP if len > 0 => {
            let ws = &mut state.lsp_bridge.intel_mut().workspace_symbols;
            ws.selected = ws.selected.saturating_sub(1);
            Some(true)
        }
        VK_DOWN if len > 0 => {
            let ws = &mut state.lsp_bridge.intel_mut().workspace_symbols;
            ws.selected = (ws.selected + 1).min(len - 1);
            Some(true)
        }
        VK_RETURN if len > 0 => {
            let idx = state.lsp_bridge.intel().workspace_symbols.selected;
            if let Err(err) = crate::workbench_app::messages::git_log_lsp::dispatch_w9_action(
                state,
                W9Msg::LspJumpWorkspaceSymbol(idx),
            ) {
                state.shell.notice = Some(err);
            }
            Some(true)
        }
        _ => Some(true),
    }
}

fn handle_code_actions_key(state: &mut WorkbenchState, vk: u32) -> Option<bool> {
    let len = state.lsp_bridge.intel().code_actions.items.len();
    match vk {
        VK_UP if len > 0 => {
            let ca = &mut state.lsp_bridge.intel_mut().code_actions;
            ca.selected = ca.selected.saturating_sub(1);
            Some(true)
        }
        VK_DOWN if len > 0 => {
            let ca = &mut state.lsp_bridge.intel_mut().code_actions;
            ca.selected = (ca.selected + 1).min(len - 1);
            Some(true)
        }
        VK_RETURN if len > 0 => {
            let idx = state.lsp_bridge.intel().code_actions.selected;
            if let Err(err) = crate::workbench_app::messages::git_log_lsp::dispatch_w9_action(
                state,
                W9Msg::LspApplyCodeAction(idx),
            ) {
                state.shell.notice = Some(err);
            }
            Some(true)
        }
        _ => None,
    }
}

fn handle_peek_key(state: &mut WorkbenchState, vk: u32) -> Option<bool> {
    let len = state.lsp_bridge.peek().locations.len();
    match vk {
        VK_UP if len > 0 => {
            let peek = state.lsp_bridge.peek_mut();
            peek.selected = peek.selected.saturating_sub(1);
            Some(true)
        }
        VK_DOWN if len > 0 => {
            let peek = state.lsp_bridge.peek_mut();
            peek.selected = (peek.selected + 1).min(len - 1);
            Some(true)
        }
        VK_RETURN if len > 0 => {
            let idx = state.lsp_bridge.peek().selected;
            if let Err(err) = crate::workbench_app::messages::git_log_lsp::dispatch_w9_action(
                state,
                W9Msg::LspJumpPeek(idx),
            ) {
                state.shell.notice = Some(err);
            }
            Some(true)
        }
        _ => None,
    }
}

fn refresh_workspace_symbols(state: &mut WorkbenchState, query: &str) {
    let request = crate::workbench_app::lsp::real_ops::async_aux::AuxRequest::WorkspaceSymbols(
        query.to_owned(),
    );
    let _ = super::async_aux::begin(state, request);
}
