// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 input bridge: Diff `F7`/`Shift+F7`/`F4`/Shift+Wheel and LSP keys/hover dwell.

#[path = "diff_lsp_events/actions.rs"]
mod actions;
pub(crate) mod async_aux;
pub(crate) mod async_navigation;

pub(crate) use actions::{
    dispatch_code_action_command, handle_code_actions, handle_signature_help,
    handle_workspace_symbols,
};

use std::time::Instant;

use kpui::platform::PlatformEvent;
use kpui::prelude::EventCtx;

use crate::workbench_app::controller::DIFF_HORIZONTAL_SCROLL_COLS;
use crate::workbench_app::lsp::real_ops::async_aux::AuxRequest;
use crate::workbench_app::lsp::real_ops::async_navigation::NavigationKind;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::git_log_lsp::jump_diff_to_source;
use crate::workbench_app::shell_state::{ActiveInput, ScrollRegion};

const VK_ESCAPE: u32 = 0x1B;
const VK_RETURN: u32 = 0x0D;
const VK_SPACE: u32 = 0x20;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_B: u32 = 0x42;
const VK_F: u32 = 0x46;
const VK_P: u32 = 0x50;
const VK_Q: u32 = 0x51;
const VK_T: u32 = 0x54;
const VK_F2: u32 = 0x71;
const VK_F4: u32 = 0x73;
const VK_F7: u32 = 0x76;
const VK_F12: u32 = 0x7B;
const VK_OEM_PERIOD: u32 = 0xBE;
const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const MOD_ALT: u16 = 4;

/// Handles Wave 9 Diff/LSP/Git-Log events before standard routing, returning `Some(rebuild)`.
pub(super) fn try_handle_w9_event(
    state: &mut WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
    event: &PlatformEvent,
    shift_held: bool,
) -> Option<bool> {
    match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            modifiers,
            ..
        } => handle_w9_key(state, *virtual_key, *modifiers),
        PlatformEvent::TextInput { text, .. } => actions::try_handle_popup_text(state, text),
        PlatformEvent::PointerWheel { delta, .. } if !super::has_blocking_overlay(state) => {
            handle_diff_horizontal_wheel(state, ctx, delta.x.0, delta.y.0, shift_held)
        }
        PlatformEvent::IdleTimeout => {
            let now = Instant::now();
            let mut changed = state.lsp_bridge.poll_navigation_feedback(now);
            changed |= async_aux::poll_auto_triggers(state, now);
            if let Some(trigger) = state.lsp_bridge.poll_hover_due(now) {
                async_navigation::begin_hover(state, trigger.key.byte_offset as u64);
                changed = true;
            }
            changed.then_some(true)
        }
        _ => None,
    }
}

/// Dismisses ONLY the single highest-priority Wave 9 transient overlay.
///
/// Priority order matches visual stacking from topmost modal down to passive hover card.
pub(crate) fn dismiss_top_w9_overlay(state: &mut WorkbenchState) -> bool {
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let log = c.git_log_mut();
        if log.destructive_guard().is_some() {
            log.cancel_destructive_reset();
            return true;
        }
        if log.commit_menu().is_some() {
            log.close_commit_menu();
            return true;
        }
        if log.active_filter_dropdown().is_open() {
            log.close_filter_dropdown();
            return true;
        }
    }
    if state.lsp_bridge.completion().is_open()
        || state.lsp_bridge.active_hover().is_some()
        || state.lsp_bridge.signature_help().open
        || state.lsp_bridge.peek().open
        || state.lsp_bridge.rename_preview().open
        || state.lsp_bridge.intel().code_actions.open
        || state.lsp_bridge.intel().workspace_symbols.open
    {
        async_navigation::clear_hover(state);
        state.lsp_bridge.cancel_navigation_request();
        state.lsp_bridge.cancel_navigation_feedback();
        state.lsp_bridge.close_popups();
        return true;
    }
    false
}

fn handle_w9_key(state: &mut WorkbenchState, virtual_key: u32, modifiers: u16) -> Option<bool> {
    let exact_mods = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT);
    // Higher-priority blocking modals (close confirm, settings, palette, branch/tab menus) own Esc first.
    if super::has_blocking_overlay(state) {
        return None;
    }
    if virtual_key == VK_ESCAPE && dismiss_top_w9_overlay(state) {
        return Some(true);
    }
    if let Some(handled) = actions::try_handle_popup_key(state, virtual_key, exact_mods) {
        return Some(handled);
    }
    if super::diff_toolbar_active(state) {
        if virtual_key == VK_F7 && exact_mods == 0 {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                c.git_log_mut().next_hunk();
                return Some(true);
            }
        } else if virtual_key == VK_F7 && exact_mods == MOD_SHIFT {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                c.git_log_mut().prev_hunk();
                return Some(true);
            }
        } else if virtual_key == VK_F4 && exact_mods == 0 {
            if let Err(err) = jump_diff_to_source(state) {
                state.shell.notice = Some(err);
            }
            return Some(true);
        }
    }
    if state.shell.active_input == ActiveInput::Editor && super::filter::editor_owns_input(state) {
        return handle_editor_lsp_key(state, virtual_key, exact_mods);
    }
    None
}

/// Synchronizes the language server status and its localized Settings label after background work.
pub(super) fn sync_lsp_status(
    state: &mut WorkbenchState,
    status: crate::workbench_app::lsp::LspServerStatus,
    label: String,
) {
    use crate::workbench_app::lsp::LspServerStatus;
    use crate::workbench_app::lsp_bridge::LspRuntimeStatus;
    state.shell.settings.lsp_status_label = label;
    state.lsp_bridge.set_runtime_status(match status {
        LspServerStatus::Running(name) => LspRuntimeStatus::Running(name),
        LspServerStatus::Failed(error) => LspRuntimeStatus::Failed(error),
        LspServerStatus::Idle | LspServerStatus::Disabled => LspRuntimeStatus::Idle,
    });
}

/// Applies a non-blocking background LSP inlay-hint / document-symbol batch if non-empty.
pub(super) fn apply_lsp_intel(
    state: &mut WorkbenchState,
    batch: Option<(
        u64,
        Vec<kode_lsp::InlayHintItem>,
        Vec<kode_lsp::LspDocumentSymbol>,
    )>,
) -> bool {
    let Some((rev, hints, syms)) = batch else {
        return false;
    };
    let mut changed = false;
    if !hints.is_empty() {
        state.lsp_bridge.intel_mut().set_inlay_hints(rev, hints);
        changed = true;
    }
    if !syms.is_empty() {
        state.lsp_bridge.intel_mut().set_document_symbols(rev, syms);
        changed = true;
    }
    changed
}

pub(crate) fn handle_ctrl_space(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some(' ');
    let (items, prefix, start_col, version) = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| {
            let (p, s) = super::lsp_local::current_completion_prefix_and_start(&c);
            let v = c.active_document_snapshot().map_or(0, |(_, rev)| rev);
            (super::lsp_local::build_local_completions(&c), p, s, v)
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
    let _ = async_aux::begin(state, AuxRequest::Completion);
    true
}

/// Routes popup navigation keys while a W9 picker or preview owns focus.
pub(super) fn route_popup_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> bool {
    actions::try_handle_popup_key(state, virtual_key, exact_mods).unwrap_or(false)
}

/// Routes typed text into an editable W9 rename preview or workspace symbol picker.
pub(super) fn route_popup_text(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    actions::try_handle_popup_text(state, text)
}

/// Routes one editor-owned LSP key chord through the unified input target.
pub(super) fn route_editor_lsp_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    handle_editor_lsp_key(state, virtual_key, exact_mods)
}

fn handle_editor_lsp_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if state.lsp_bridge.completion_is_open()
        && exact_mods == 0
        && let Some(handled) = actions::handle_completion_key(state, virtual_key)
    {
        return Some(handled);
    }
    if virtual_key == VK_SPACE && exact_mods == MOD_CONTROL {
        return Some(handle_ctrl_space(state));
    }
    if virtual_key == VK_Q && exact_mods == MOD_CONTROL {
        return Some(handle_show_hover(state));
    }
    if virtual_key == VK_P && exact_mods == MOD_CONTROL {
        return Some(handle_signature_help(state));
    }
    if virtual_key == VK_RETURN && exact_mods == MOD_ALT {
        let fixes = crate::workbench_app::lsp::sync::json_diag::quick_fix::collect_at_cursor(state);
        if fixes.len() >= 2 {
            state.lsp_bridge.close_popups();
            state.lsp_bridge.intel_mut().open_builtin_code_actions(fixes);
            return Some(true);
        }
        if crate::workbench_app::lsp::sync::json_diag::quick_fix::try_apply_at_cursor_or_hover(
            state, None,
        ) {
            return Some(true);
        }
        return Some(handle_code_actions(state));
    }
    if virtual_key == VK_OEM_PERIOD && exact_mods == MOD_CONTROL {
        return Some(handle_code_actions(state));
    }
    if exact_mods == MOD_ALT
        && (virtual_key == VK_UP || virtual_key == VK_DOWN)
        && let Some(handled) = actions::handle_signature_cycle_key(state, virtual_key)
    {
        return Some(handled);
    }
    if virtual_key == VK_T && exact_mods == MOD_CONTROL {
        return Some(handle_workspace_symbols(state));
    }
    if virtual_key == VK_F12 && exact_mods == 0 {
        return Some(handle_go_to_definition(state));
    }
    if virtual_key == VK_F12 && exact_mods == MOD_SHIFT
        || virtual_key == VK_F7 && exact_mods == MOD_ALT
    {
        return Some(handle_find_references(state));
    }
    if virtual_key == VK_B && exact_mods == (MOD_CONTROL | MOD_ALT) {
        return Some(async_navigation::begin_navigation(state, NavigationKind::Implementation, None, None));
    }
    if virtual_key == VK_F2
        && let Some(handled) =
            super::editor::p7_keys::handle_diagnostic_jump_key(state, virtual_key, exact_mods)
    {
        return Some(handled);
    }
    if virtual_key == VK_F && exact_mods == (MOD_SHIFT | MOD_ALT) {
        return Some(
            crate::workbench_app::messages::reduce_tools::format_save::format_selection_or_document(
                state,
            ),
        );
    }
    if exact_mods == (MOD_CONTROL | MOD_ALT)
        && (virtual_key == VK_LEFT || virtual_key == VK_RIGHT)
        && state
            .controller
            .try_borrow()
            .is_ok_and(|c| c.split_layout().split_active)
    {
        return None;
    }
    if (exact_mods == (MOD_CONTROL | MOD_ALT) || exact_mods == MOD_ALT)
        && (virtual_key == VK_LEFT || virtual_key == VK_RIGHT)
    {
        return Some(super::tabs::nav::navigate_unified_history(state, virtual_key == VK_RIGHT));
    }
    None
}

fn handle_diff_horizontal_wheel(
    state: &mut WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
    delta_x: f32,
    delta_y: f32,
    shift_held: bool,
) -> Option<bool> {
    if !super::diff_toolbar_active(state) {
        return None;
    }
    // Only intercept horizontal wheel when committed bounds confirm the pointer hovers Diff.
    if let Some(pos) = state.shell.w6.last_pointer_pos {
        let region = if let Some(event_ctx) = ctx {
            super::wheel::resolve_scroll_region_from_ctx(&state.shell, event_ctx, pos, true)
        } else {
            state
                .shell
                .w6
                .last_scroll_region
                .unwrap_or(ScrollRegion::Diff)
        };
        if region != ScrollRegion::Diff {
            return None;
        }
    }
    let raw_delta = if delta_x.is_finite() && delta_x != 0.0 {
        delta_x
    } else if shift_held && delta_y.is_finite() && delta_y != 0.0 {
        delta_y
    } else {
        return None;
    };
    let steps = (-raw_delta / 40.0).round() as isize;
    let delta_cols = if steps == 0 {
        if raw_delta > 0.0 {
            -DIFF_HORIZONTAL_SCROLL_COLS
        } else {
            DIFF_HORIZONTAL_SCROLL_COLS
        }
    } else {
        steps.saturating_mul(DIFF_HORIZONTAL_SCROLL_COLS)
    };
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return Some(false);
    };
    let before = c.git_log().current_diff_viewport_state().scroll_col;
    let after = c.git_log_mut().scroll_horizontal(delta_cols);
    Some(after != before)
}

/// Shows live LSP hover documentation anchored explicitly at the caret (`Ctrl+Q`).
pub(crate) fn handle_show_hover(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('q');
    // Clear any stale card before dispatching so the new request captures the bumped generation.
    let _ = state.lsp_bridge.clear_pointer_hover_keep_navigation();
    if async_aux::begin(state, AuxRequest::QuickHover).is_err() {
        let _ = async_aux::show_local_hover_fallback(state);
    }
    true
}

/// Starts definition lookup without waiting for the language server.
pub(crate) fn handle_go_to_definition(state: &mut WorkbenchState) -> bool {
    async_navigation::begin_navigation(state, NavigationKind::Definition, None, None)
}

/// Starts type definition lookup without waiting for the language server.
pub(crate) fn handle_go_to_type_definition(state: &mut WorkbenchState) -> bool {
    async_navigation::begin_navigation(state, NavigationKind::TypeDefinition, None, None)
}

/// Starts explicit references lookup without changing the hover slot.
pub(crate) fn handle_find_references(state: &mut WorkbenchState) -> bool {
    async_navigation::begin_navigation(state, NavigationKind::References, None, None)
}

pub(crate) fn handle_rename_preview(state: &mut WorkbenchState) -> bool {
    let snap = state
        .controller
        .try_borrow()
        .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
        .and_then(|c| c.lsp_prepare_rename_snapshot());
    let symbol = match snap {
        Ok(prepared) => prepared.symbol,
        Err(err) => {
            state.shell.notice = Some(err);
            return true;
        }
    };
    // Query preview edits with a distinct ASCII probe identifier; the modal still prefills `symbol`.
    let new_name = format!("{symbol}_renamed");
    let request = AuxRequest::Rename { symbol, new_name, apply: false };
    if let Err(error) = async_aux::begin(state, request) {
        state.shell.notice = Some(error);
    }
    true
}

pub(crate) fn handle_format_document(state: &mut WorkbenchState) -> bool {
    let tab_size = u32::from(state.shell.settings.tab_size.max(1));
    let request = AuxRequest::Formatting { tab_size, insert_spaces: true };
    if let Err(error) = async_aux::begin(state, request) {
        state.shell.notice = Some(error);
    }
    true
}

pub(crate) fn handle_format_range(state: &mut WorkbenchState, range: kode_lsp::Utf8Range) -> bool {
    let tab_size = u32::from(state.shell.settings.tab_size.max(1));
    let request = AuxRequest::RangeFormatting { range, tab_size, insert_spaces: true };
    if let Err(error) = async_aux::begin(state, request) {
        state.shell.notice = Some(error);
    }
    true
}

/// Restores history if the target cannot be opened, preserving the user's navigation stacks.
#[cfg(test)]
fn navigate_lsp_history(state: &mut WorkbenchState, go_back: bool) -> bool {
    let (current, current_scroll) = match state.controller.try_borrow() {
        Ok(controller) => (
            controller.lsp_origin_at_offset(controller.active_view_state().offset),
            controller.active_view_state().scroll_line,
        ),
        Err(_) => return false,
    };
    let Some(current) = current else {
        return false;
    };
    state
        .lsp_bridge
        .remember_origin_scroll(current.clone(), current_scroll);
    let checkpoint = state.lsp_bridge.navigation_checkpoint();
    let scroll_checkpoint = state.lsp_bridge.scroll_marks_snapshot();
    let dest = if go_back {
        state.lsp_bridge.navigate_back(current)
    } else {
        state.lsp_bridge.navigate_forward(current)
    };
    let Some(target) = dest else {
        state.lsp_bridge.restore_navigation_checkpoint(checkpoint);
        state.lsp_bridge.restore_scroll_marks(scroll_checkpoint);
        return false;
    };
    let restore_scroll = state.lsp_bridge.saved_scroll_for(&target);
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
        .and_then(|mut c| c.open_lsp_location(&target));
    match result {
        Ok(()) => {
            if let Some(line) = restore_scroll
                && let Ok(mut controller) = state.controller.try_borrow_mut()
            {
                controller.restore_lsp_scroll_line(line);
            }
            async_navigation::clear_hover(state);
        }
        Err(error) => {
            state.lsp_bridge.restore_navigation_checkpoint(checkpoint);
            state.lsp_bridge.restore_scroll_marks(scroll_checkpoint);
            state.shell.notice = Some(error);
        }
    }
    true
}
