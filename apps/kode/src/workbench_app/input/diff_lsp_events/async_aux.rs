// @author kongweiguang
#![deny(unsafe_code)]

//! Wake-driven completion, resolve, signature, command, and edit-query integration.

use std::time::Instant;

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

/// Handles one typed editor character for auto-completion, client filtering, and signature help.
///
/// Designed for direct invocation from `input/editor/edit_entry.rs` so typing `.`, `::`, `->`,
/// identifiers (`120 ms` debounce), `(`, `,` (`90 ms` debounce), and `)` feels instantaneous
/// without ever raising `VersionMismatch`.
pub(crate) fn on_editor_char_for_lsp(state: &mut WorkbenchState, ch: char, now: Instant) {
    if state.ime_composing {
        return;
    }
    let (prefix, _start_col) = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| super::super::lsp_local::current_completion_prefix_and_start(&c))
        .unwrap_or_default();
    if let Some(trigger) = state.lsp_bridge.on_completion_char_typed(ch, &prefix, now)
        && trigger.is_some()
    {
        let _ = begin(state, AuxRequest::Completion);
    }
    if ch == ')' {
        state.lsp_bridge.signature_help_mut().close();
    } else if state.lsp_bridge.signature_help().is_trigger_char(ch) {
        let open_col = state.controller.try_borrow().ok().and_then(|c| {
            let (_, _, col) = c.active_nav_location()?;
            Some(col as usize)
        });
        state
            .lsp_bridge
            .signature_help_mut()
            .schedule_trigger(now, open_col);
    }
}

/// Updates client-side completion filtering on Backspace without triggering `VersionMismatch`.
pub(crate) fn on_editor_backspace_for_lsp(state: &mut WorkbenchState) {
    let (prefix, start_col) = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| super::super::lsp_local::current_completion_prefix_and_start(&c))
        .unwrap_or_default();
    let col_byte = start_col.saturating_add(prefix.len());
    state.lsp_bridge.on_completion_backspace(&prefix, col_byte);
}

/// Fires any due debounced completion (`120 ms`) or signature-help (`90 ms`) request.
pub(super) fn poll_auto_triggers(state: &mut WorkbenchState, now: Instant) -> bool {
    let mut changed = false;
    if state.lsp_bridge.poll_completion_due(now).is_some() {
        let _ = begin(state, AuxRequest::Completion);
        changed = true;
    }
    if state.lsp_bridge.signature_help_mut().poll_due(now) {
        let _ = begin(state, AuxRequest::Signature);
        changed = true;
    }
    changed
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
        // Explicit user-initiated rename requests must not be discarded by pointer hover churn.
        let hover_matches = completion.slot == AuxSlot::Rename
            || completion.pointer_hover_gen == state.lsp_bridge.pointer_hover_gen();
        if live.as_ref() != Some(&completion.context)
            || completion.symbol_offset != offset
            || !hover_matches
        {
            continue;
        }
        match completion.value {
            Ok(value) => changed |= apply(state, value),
            Err(QueryFailure::Failed(_)) if completion.slot == AuxSlot::QuickHover => {
                changed |= show_local_hover_fallback(state);
            }
            Err(QueryFailure::Failed(error))
                if !matches!(
                    completion.slot,
                    AuxSlot::Completion
                        | AuxSlot::CompletionResolve
                        | AuxSlot::QuickHover
                        | AuxSlot::Signature
                        | AuxSlot::WorkspaceSymbols
                ) =>
            {
                if matches!(completion.slot, AuxSlot::Formatting)
                    && crate::workbench_app::messages::reduce_tools::format_save::try_start_external_format_async(state)
                {
                    changed = true;
                    continue;
                }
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
            let (prefix, start_col, version) = state
                .controller
                .try_borrow()
                .ok()
                .map(|controller| {
                    let (p, s) =
                        super::super::lsp_local::current_completion_prefix_and_start(&controller);
                    let v = controller
                        .active_document_snapshot()
                        .map_or(0, |(_, rev)| rev);
                    (p, s, v)
                })
                .unwrap_or_default();
            let _ = state.lsp_bridge.open_completion_with_origin(
                version,
                start_col,
                items,
                &prefix,
                None,
                state.ime_composing,
            );
        }
        AuxValue::CompletionResolve {
            index,
            documentation,
        } => {
            if let Some(doc) = documentation {
                state.lsp_bridge.store_resolved_completion_doc(index, doc);
            } else {
                return false;
            }
        }
        AuxValue::QuickHover(card) => {
            if let Some(card) = card {
                // Anchor Ctrl+Q hover explicitly at the caret (never guessed from line/col).
                state
                    .lsp_bridge
                    .trigger_quick_doc_card(card, crate::workbench_app::lsp_bridge::HoverAnchor::Caret);
            } else {
                return show_local_hover_fallback(state);
            }
        }
        AuxValue::Signature(result) => {
            if result.signatures.is_empty() {
                return false;
            }
            state.lsp_bridge.open_signature_help_result(result);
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
                state
                    .lsp_bridge
                    .open_rename_preview_for_edit(symbol, new_name, plan);
            }
        }
        AuxValue::Formatting { revision, edits } => apply_formatting(state, revision, &edits),
        AuxValue::CodeActionsWithCommands { items, commands } => {
            if items.is_empty() {
                state.shell.notice = Some(tr("dialog-lsp-no-code-actions"));
            } else {
                state.lsp_bridge.close_popups();
                state
                    .lsp_bridge
                    .intel_mut()
                    .open_code_actions_with_commands(items, commands);
            }
        }
        AuxValue::CommandExecuted { title } => {
            state.shell.notice = Some(tr_args(
                "dialog-lsp-code-action-applied",
                &[
                    ("title", ArgValue::Str(&title)),
                    ("count", ArgValue::Int(1)),
                ],
            ));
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

/// Displays the bounded local source-line hover fallback when LSP is unavailable or returns `null`.
pub(super) fn show_local_hover_fallback(state: &mut WorkbenchState) -> bool {
    let Some((doc, _line, _col)) = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| super::super::lsp_local::build_local_hover_doc(&c))
    else {
        return false;
    };
    state.lsp_bridge.trigger_quick_doc(doc, 0, 0);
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
