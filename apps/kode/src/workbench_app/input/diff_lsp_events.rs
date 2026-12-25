// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 input bridge: Diff `F7`/`Shift+F7`/`F4`/Shift+Wheel and LSP keys/hover dwell.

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
const VK_P: u32 = 0x50;
const VK_Q: u32 = 0x51;
const VK_F4: u32 = 0x73;
const VK_F7: u32 = 0x76;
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
pub(super) fn dismiss_top_w9_overlay(state: &mut WorkbenchState) -> bool {
    if state.lsp_bridge.pending_trust_prompt().is_some() {
        state.lsp_bridge.dismiss_trust_prompt();
        return true;
    }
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
    if state.lsp_bridge.completion().is_open() || state.lsp_bridge.active_hover().is_some() {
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
        if virtual_key == VK_SPACE && exact_mods == MOD_CONTROL {
            state.shell.suppress_ctrl_char = Some(' ');
            if !state.shell.settings.workspace_trusted {
                let root = state
                    .controller
                    .try_borrow()
                    .ok()
                    .map(|c| std::path::PathBuf::from(c.workspace_root_str()));
                if let Some(root) = root {
                    state.lsp_bridge.refresh_discovery(&[]);
                    if let Some(name) = state.lsp_bridge.first_discovered_name() {
                        let _ = state.lsp_bridge.request_server_launch(&name, &root);
                    }
                }
            } else {
                // Trusted workspace: extract real local symbols/identifiers when no external LSP cache exists.
                let items = state
                    .controller
                    .try_borrow()
                    .ok()
                    .map(|c| super::lsp_local::build_local_completions(&c))
                    .unwrap_or_default();
                state.lsp_bridge.request_completion(items);
            }
            return Some(true);
        }
        if virtual_key == VK_Q && exact_mods == MOD_CONTROL {
            state.shell.suppress_ctrl_char = Some('q');
            let (doc, line, col) = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| super::lsp_local::build_local_hover_doc(&c))
                .unwrap_or_else(|| ("No active document".to_owned(), 1, 1));
            state
                .lsp_bridge
                .trigger_quick_doc(doc, col as i32, line as i32);
            return Some(true);
        }
        if virtual_key == VK_P && exact_mods == MOD_CONTROL {
            state.shell.suppress_ctrl_char = Some('p');
            let (sigs, active_param) = state
                .controller
                .try_borrow()
                .ok()
                .map(|c| super::lsp_local::build_local_signature_help(&c))
                .unwrap_or_default();
            state.lsp_bridge.open_signature_help(sigs, active_param);
            return Some(true);
        }
        if exact_mods == MOD_ALT && (virtual_key == VK_LEFT || virtual_key == VK_RIGHT) {
            return Some(navigate_lsp_history(state, virtual_key == VK_LEFT));
        }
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
