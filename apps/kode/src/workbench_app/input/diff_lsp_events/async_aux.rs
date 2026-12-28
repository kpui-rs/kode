// @author kongweiguang
#![deny(unsafe_code)]

//! Wake-driven completion and edit-query integration for the workbench.

use crate::workbench_app::lsp::real_ops::async_aux::{AuxRequest, AuxSlot, AuxValue};
use crate::workbench_app::lsp::real_ops::async_navigation::QueryFailure;
use crate::workbench_app::messages::WorkbenchState;

/// Schedules an auxiliary query while leaving the editor responsive.
pub(crate) fn begin(state: &mut WorkbenchState, request: AuxRequest) -> Result<(), String> {
    let generation = state.lsp_bridge.pointer_hover_gen();
    let slots = state.lsp_bridge.auxiliary_slots();
    let mut slots = slots
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state
        .controller
        .try_borrow_mut()
        .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))?
        .start_lsp_aux(&mut slots, generation, request)
}

/// Applies completed auxiliary requests only while their view, cursor, and generation still match.
pub(crate) fn poll(state: &mut WorkbenchState) -> bool {
    let mut changed = false;
    loop {
        let (live, offset) = match state.controller.try_borrow() {
            Ok(controller) => (
                controller.lsp_interaction_context(),
                controller.active_view_state().offset,
            ),
            Err(_) => return changed,
        };
        let slots = state.lsp_bridge.auxiliary_slots();
        let completion = slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next();
        let Some(completion) = completion else {
            return changed;
        };
        if live.as_ref() != Some(&completion.context)
            || completion.symbol_offset != offset
            || completion.pointer_hover_gen != state.lsp_bridge.pointer_hover_gen()
        {
            continue;
        }
        match completion.value {
            Ok(value) => changed |= apply(state, value),
            Err(QueryFailure::Failed(error))
                if !matches!(
                    completion.slot,
                    AuxSlot::Completion
                        | AuxSlot::QuickHover
                        | AuxSlot::Signature
                        | AuxSlot::WorkspaceSymbols
                ) =>
            {
                state.shell.notice = Some(error);
                changed = true;
            }
            Err(_) => {}
        }
    }
}

/// Applies one validated auxiliary value and keeps mutation behind existing controller checks.
#[allow(
    clippy::too_many_lines,
    reason = "Single auxiliary response dispatch table"
)]
fn apply(state: &mut WorkbenchState, value: AuxValue) -> bool {
    use crate::workbench_app::i18n::{tr, tr_args};
    use kode_core::i18n::ArgValue;
    match value {
        AuxValue::Completion(items) => {
            if items.is_empty() {
                return false;
            }
            let prefix = state
                .controller
                .try_borrow()
                .ok()
                .map(|controller| super::super::lsp_local::current_completion_prefix(&controller))
                .unwrap_or_default();
            let _ = state
                .lsp_bridge
                .request_ranked_completion(items, &prefix, state.ime_composing);
        }
        AuxValue::QuickHover(body) => {
            let Some(body) = body else {
                return false;
            };
            let (line, col) = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_nav_location())
                .map_or((1, 1), |(_, l, c)| (l, c));
            state
                .lsp_bridge
                .trigger_quick_doc(body, col as i32, line as i32);
        }
        AuxValue::Signature(result) => {
            if result.signatures.is_empty() {
                return false;
            }
            state
                .lsp_bridge
                .open_signature_help(result.signatures, result.active_parameter);
        }
        AuxValue::Rename {
            symbol,
            new_name,
            apply,
            plan,
        } => {
            if apply {
                let result = state
                    .controller
                    .try_borrow_mut()
                    .map_err(|_| tr("dialog-lsp-controller-busy"))
                    .and_then(|mut controller| controller.lsp_apply_pending_rename(&plan));
                state.shell.notice = Some(match result {
                    Ok(count) => tr_args(
                        "dialog-lsp-rename-applied",
                        &[("count", ArgValue::Int(count as i64))],
                    ),
                    Err(error) => error,
                });
            } else if plan.files.is_empty() {
                state.shell.notice = Some(tr("dialog-lsp-no-rename"));
            } else {
                state.lsp_bridge.close_popups();
                state.lsp_bridge.open_rename_preview(symbol, new_name, plan);
            }
        }
        AuxValue::Formatting { revision, edits } => apply_formatting(state, revision, &edits),
        AuxValue::CodeActions(items) => {
            if items.is_empty() {
                state.shell.notice = Some(tr("dialog-lsp-no-code-actions"));
            } else {
                state.lsp_bridge.close_popups();
                state.lsp_bridge.intel_mut().open_code_actions(items);
            }
        }
        AuxValue::WorkspaceSymbols { query, items } => {
            let ws = &state.lsp_bridge.intel().workspace_symbols;
            if !ws.open || ws.query != query {
                return false;
            }
            state
                .lsp_bridge
                .intel_mut()
                .set_workspace_symbol_items(items);
        }
    }
    true
}

/// Applies formatting only to the revision captured at dispatch and reports the outcome.
fn apply_formatting(state: &mut WorkbenchState, revision: u64, edits: &[kode_lsp::TextEdit]) {
    use crate::workbench_app::i18n::{tr, tr_args};
    use kode_core::i18n::ArgValue;
    let count = edits.len();
    let result = if edits.is_empty() {
        Ok(())
    } else {
        state
            .controller
            .try_borrow_mut()
            .map_err(|_| tr("dialog-lsp-controller-busy"))
            .and_then(|mut controller| controller.apply_lsp_text_edits(revision, edits))
    };
    state.shell.notice = Some(match result {
        Ok(()) if count == 0 => tr("dialog-lsp-format-noop"),
        Ok(()) => tr_args(
            "dialog-lsp-format-done",
            &[("count", ArgValue::Int(count as i64))],
        ),
        Err(error) => error,
    });
}
