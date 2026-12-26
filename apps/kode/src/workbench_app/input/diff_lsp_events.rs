// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 input bridge: Diff `F7`/`Shift+F7`/`F4`/Shift+Wheel and LSP keys/hover dwell.

#[path = "diff_lsp_events/actions.rs"]
mod actions;

pub(crate) use actions::{handle_code_actions, handle_signature_help, handle_workspace_symbols};

use std::time::Instant;

use kpui::platform::PlatformEvent;
use kpui::prelude::EventCtx;

use crate::workbench_app::controller::DIFF_HORIZONTAL_SCROLL_COLS;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::git_log_lsp::jump_diff_to_source;
use crate::workbench_app::shell_state::{ActiveInput, ScrollRegion};

const VK_ESCAPE: u32 = 0x1B;
const VK_SPACE: u32 = 0x20;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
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
            state.lsp_bridge.poll_hover_due(Instant::now()).map(|_| true)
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
pub(super) fn sync_lsp_status(state: &mut WorkbenchState, status: crate::workbench_app::lsp::LspServerStatus, label: String) {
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
    batch: Option<(u64, Vec<kode_lsp::InlayHintItem>, Vec<kode_lsp::LspDocumentSymbol>)>,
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
    let items = state
        .controller
        .try_borrow_mut()
        .ok()
        .map(|mut c| {
            c.lsp_live_completion()
                .unwrap_or_else(|| super::lsp_local::build_local_completions(&c))
        })
        .unwrap_or_default();
    state.lsp_bridge.request_completion(items);
    true
}

fn handle_editor_lsp_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if virtual_key == VK_SPACE && exact_mods == MOD_CONTROL {
        return Some(handle_ctrl_space(state));
    }
    if virtual_key == VK_Q && exact_mods == MOD_CONTROL {
        return Some(handle_show_hover(state));
    }
    if virtual_key == VK_P && exact_mods == MOD_CONTROL {
        return Some(handle_signature_help(state));
    }
    if virtual_key == VK_OEM_PERIOD && exact_mods == MOD_CONTROL {
        return Some(handle_code_actions(state));
    }
    if virtual_key == VK_T && exact_mods == MOD_CONTROL {
        return Some(handle_workspace_symbols(state));
    }
    if virtual_key == VK_F12 && exact_mods == 0 {
        return Some(handle_go_to_definition(state));
    }
    if virtual_key == VK_F12 && exact_mods == MOD_SHIFT {
        return Some(handle_find_references(state));
    }
    if virtual_key == VK_F2 && exact_mods == 0 {
        return Some(handle_rename_preview(state));
    }
    if virtual_key == VK_F && exact_mods == (MOD_SHIFT | MOD_ALT) {
        return Some(handle_format_document(state));
    }
    if exact_mods == MOD_ALT && (virtual_key == VK_LEFT || virtual_key == VK_RIGHT) {
        return Some(navigate_lsp_history(state, virtual_key == VK_LEFT));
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
            state.shell.w6.last_scroll_region.unwrap_or(ScrollRegion::Diff)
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

/// Shows live LSP hover documentation (falling back locally when offline).
pub(crate) fn handle_show_hover(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('q');
    let (doc, line, col) = state
        .controller
        .try_borrow_mut()
        .ok()
        .and_then(|mut c| {
            c.lsp_live_hover()
                .or_else(|| super::lsp_local::build_local_hover_doc(&c))
        })
        .unwrap_or_else(|| ("No active document".to_owned(), 1, 1));
    state
        .lsp_bridge
        .trigger_quick_doc(doc, col as i32, line as i32);
    true
}

pub(crate) fn handle_go_to_definition(state: &mut WorkbenchState) -> bool {
    let origin = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_nav_location())
        .map(|(path, line, col)| kode_lsp::NavLocation { path, line, col });
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|mut c| {
            if !c.lsp_is_running() {
                return Err("no external LSP server running".to_owned());
            }
            c.lsp_live_definition()
        });
    match result {
        Ok(locs) if locs.len() == 1 => {
            let target = locs[0].clone();
            if let Some(from) = origin {
                let _ = state.lsp_bridge.record_navigation_jump(from, target.clone());
            }
            if let Ok(mut c) = state.controller.try_borrow_mut()
                && let Err(err) = c.open_file_at(&target.path, target.line, target.col)
            {
                state.shell.notice = Some(err);
            }
            true
        }
        Ok(locs) if !locs.is_empty() => {
            state.lsp_bridge.open_peek("Definitions".to_owned(), locs);
            true
        }
        Ok(_) => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr("dialog-lsp-no-definition"));
            true
        }
        Err(err) => {
            state.shell.notice = Some(err);
            true
        }
    }
}

pub(crate) fn handle_find_references(state: &mut WorkbenchState) -> bool {
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|mut c| {
            if !c.lsp_is_running() {
                return Err("no external LSP server running".to_owned());
            }
            c.lsp_live_references()
        });
    match result {
        Ok(locs) if !locs.is_empty() => {
            state.lsp_bridge.close_popups();
            state.lsp_bridge.open_peek("References".to_owned(), locs);
            true
        }
        Ok(_) => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr("dialog-lsp-no-references"));
            true
        }
        Err(err) => {
            state.shell.notice = Some(err);
            true
        }
    }
}

pub(crate) fn handle_rename_preview(state: &mut WorkbenchState) -> bool {
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|mut c| {
            if !c.lsp_is_running() {
                return Err("no external LSP server running".to_owned());
            }
            c.lsp_live_rename_preview()
        });
    match result {
        Ok((symbol, new_name, plan)) if !plan.files.is_empty() => {
            state.lsp_bridge.close_popups();
            state.lsp_bridge.open_rename_preview(symbol, new_name, plan);
            true
        }
        Ok(_) => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr("dialog-lsp-no-rename"));
            true
        }
        Err(err) => {
            state.shell.notice = Some(err);
            true
        }
    }
}

pub(crate) fn handle_format_document(state: &mut WorkbenchState) -> bool {
    let tab_size = u32::from(state.shell.settings.tab_size.max(1));
    let insert_spaces = true;
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|mut c| {
            if !c.lsp_is_running() {
                return Err("no external LSP server running".to_owned());
            }
            let (rev, edits) = c.lsp_live_formatting(tab_size, insert_spaces)?;
            let count = edits.len();
            if !edits.is_empty() {
                c.apply_lsp_text_edits(rev, &edits)?;
            }
            Ok(count)
        });
    match result {
        Ok(0) => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr("dialog-lsp-format-noop"));
            true
        }
        Ok(count) => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                "dialog-lsp-format-done",
                &[("count", kode_core::i18n::ArgValue::Int(count as i64))],
            ));
            true
        }
        Err(err) => {
            state.shell.notice = Some(err);
            true
        }
    }
}

fn navigate_lsp_history(state: &mut WorkbenchState, go_back: bool) -> bool {
    let current = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_nav_location())
        .map_or(
            kode_lsp::NavLocation {
                path: String::new(),
                line: 1,
                col: 1,
            },
            |(path, line, col)| kode_lsp::NavLocation { path, line, col },
        );
    let dest = if go_back {
        state.lsp_bridge.navigate_back(current)
    } else {
        state.lsp_bridge.navigate_forward(current)
    };
    if let Some(target) = dest {
        let res = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())
            .and_then(|mut c| {
                c.open_file_at(&target.path, target.line, target.col)
                    .map(|_| ())
            });
        if let Err(err) = res {
            state.shell.notice = Some(err);
        }
        return true;
    }
    false
}
