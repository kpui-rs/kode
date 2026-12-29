// @author kongweiguang
#![deny(unsafe_code)]

//! Reducer actions for LSP Peek jump, editable Rename confirm, Code Actions, and Workspace Symbols.

use kode_core::i18n::ArgValue;

use super::super::WorkbenchState;
use crate::workbench_app::i18n::{tr, tr_args};

/// Jumps to the selected Peek Definition / References location and records nav history.
pub(super) fn reduce_lsp_jump_peek(state: &mut WorkbenchState, index: usize) -> Result<(), String> {
    let target = state.lsp_bridge.peek().locations.get(index).cloned();
    let origin = state.lsp_bridge.peek().origin.clone().or_else(|| {
        state
            .controller
            .try_borrow()
            .ok()
            .and_then(|c| c.lsp_origin_at_offset(c.active_view_state().offset))
    });
    crate::workbench_app::input::diff_lsp_events::async_navigation::clear_hover(state);
    state.lsp_bridge.close_popups();
    let Some(target) = target else {
        return Ok(());
    };
    super::super::reduce::controller_mut(state)?.open_lsp_location(&target)?;
    if let Some(from) = origin {
        let _ = state.lsp_bridge.record_navigation_jump(from, target);
    }
    Ok(())
}

/// Applies the user-confirmed Rename plan, re-querying `rust-analyzer` if `new_name` was edited.
pub(super) fn reduce_lsp_confirm_rename(state: &mut WorkbenchState) -> Result<(), String> {
    let edited_name = state.lsp_bridge.rename_preview().new_name.trim().to_owned();
    let symbol = state.lsp_bridge.rename_preview().symbol.clone();
    let cached_name = state.lsp_bridge.intel().active_rename_query_name.trim().to_owned();
    let cached_plan = state.lsp_bridge.intel_mut().take_pending_rename();
    state.lsp_bridge.close_popups();
    if !edited_name.is_empty() && edited_name != cached_name {
        let request = crate::workbench_app::lsp::real_ops::async_aux::AuxRequest::Rename {
            symbol, new_name: edited_name, apply: true,
        };
        return crate::workbench_app::input::diff_lsp_events::async_aux::begin(state, request);
    }
    let Some(plan) = cached_plan else { return Ok(()); };
    let count = super::super::reduce::controller_mut(state)?.lsp_apply_pending_rename(&plan)?;
    state.shell.notice = Some(tr_args(
        "dialog-lsp-rename-applied",
        &[("count", ArgValue::Int(count as i64))],
    ));
    Ok(())
}

/// Applies a selected Quick-Fix / Code Action's workspace edit atomically.
pub(super) fn reduce_lsp_apply_code_action(
    state: &mut WorkbenchState,
    index: usize,
) -> Result<(), String> {
    let entry = state.lsp_bridge.intel().code_actions.items.get(index).cloned();
    state.lsp_bridge.close_popups();
    let Some(entry) = entry else {
        return Ok(());
    };
    let Some(plan) = entry.plan else {
        if crate::workbench_app::input::diff_lsp_events::dispatch_code_action_command(state, index) {
            return Ok(());
        }
        state.shell.notice = Some(tr("dialog-lsp-code-action-no-edit"));
        return Ok(());
    };
    let count = super::super::reduce::controller_mut(state)?.lsp_apply_pending_rename(&plan)?;
    state.shell.notice = Some(tr_args(
        "dialog-lsp-code-action-applied",
        &[
            ("title", ArgValue::Str(&entry.title)),
            ("count", ArgValue::Int(count as i64)),
        ],
    ));
    Ok(())
}

/// Jumps directly to the chosen Workspace Symbol location and records nav history.
pub(super) fn reduce_lsp_jump_workspace_symbol(
    state: &mut WorkbenchState,
    index: usize,
) -> Result<(), String> {
    let sym = state
        .lsp_bridge
        .intel()
        .workspace_symbols
        .items
        .get(index)
        .cloned();
    let origin = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.lsp_origin_at_offset(c.active_view_state().offset));
    state.lsp_bridge.close_popups();
    let Some(sym) = sym else {
        return Ok(());
    };
    let target = kode_lsp::NavLocation {
        path: sym.path,
        line: sym.line,
        col: sym.col,
    };
    super::super::reduce::controller_mut(state)?.open_lsp_location(&target)?;
    if let Some(from) = origin {
        let _ = state.lsp_bridge.record_navigation_jump(from, target);
    }
    Ok(())
}
