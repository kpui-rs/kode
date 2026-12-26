// @author kongweiguang
#![deny(unsafe_code)]

//! Code Actions (`Ctrl+.`), Workspace Symbols (`Ctrl+T`), Signature Help, and popup keyboard nav.

use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::git_log_lsp::W9Msg;

const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;

/// Opens the live LSP Code Actions / Quick Fix popover at the cursor (`Ctrl+.`).
pub(crate) fn handle_code_actions(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('.');
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|mut c| {
            if !c.lsp_is_running() {
                return Err("no external LSP server running".to_owned());
            }
            c.lsp_live_code_actions()
        });
    match result {
        Ok(items) if !items.is_empty() => {
            state.lsp_bridge.close_popups();
            state.lsp_bridge.intel_mut().open_code_actions(items);
        }
        Ok(_) => {
            state.shell.notice = Some(tr("dialog-lsp-no-code-actions"));
        }
        Err(err) => {
            state.shell.notice = Some(err);
        }
    }
    true
}

/// Opens the live LSP Workspace Symbols picker (`Ctrl+T`).
pub(crate) fn handle_workspace_symbols(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('t');
    let query = String::new();
    let items = state
        .controller
        .try_borrow_mut()
        .ok()
        .and_then(|mut c| {
            if c.lsp_is_running() {
                c.lsp_live_workspace_symbols(&query).ok()
            } else {
                None
            }
        })
        .unwrap_or_default();
    state.lsp_bridge.close_popups();
    state
        .lsp_bridge
        .intel_mut()
        .open_workspace_symbols(query, items);
    true
}

/// Opens live LSP Signature Help (or local fallback) at the active cursor (`Ctrl+P`).
pub(crate) fn handle_signature_help(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('p');
    let (sigs, active_param) = state
        .controller
        .try_borrow_mut()
        .ok()
        .map(|mut c| {
            c.lsp_live_signature_help().map_or_else(
                || super::super::lsp_local::build_local_signature_help(&c),
                |res| (res.signatures, res.active_parameter),
            )
        })
        .unwrap_or_default();
    state.lsp_bridge.open_signature_help(sigs, active_param);
    true
}

/// Handles navigation/confirm keys when Peek, Rename Preview, Code Actions, or Workspace Symbols is open.
pub(super) fn try_handle_popup_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if exact_mods != 0 {
        return None;
    }
    if state.lsp_bridge.rename_preview().open {
        return handle_rename_key(state, virtual_key);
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
        let name = &mut state.lsp_bridge.rename_preview_mut().new_name;
        for ch in text.chars() {
            if !ch.is_control() && (ch.is_alphanumeric() || ch == '_') {
                name.push(ch);
            }
        }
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

fn handle_rename_key(state: &mut WorkbenchState, vk: u32) -> Option<bool> {
    match vk {
        VK_BACK => {
            state.lsp_bridge.rename_preview_mut().new_name.pop();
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
    let items = state
        .controller
        .try_borrow_mut()
        .ok()
        .and_then(|mut c| {
            if c.lsp_is_running() {
                c.lsp_live_workspace_symbols(query).ok()
            } else {
                None
            }
        })
        .unwrap_or_default();
    state
        .lsp_bridge
        .intel_mut()
        .set_workspace_symbol_items(items);
}
