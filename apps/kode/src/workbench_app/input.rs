// @author kongweiguang

//! Normalized keyboard, wheel, text, and IME event routing for `WorkbenchApp`.

mod branch;
mod cursor_nav;
pub(crate) mod editor;
pub(crate) mod esc_double_shift;
#[cfg(test)]
pub(crate) use self::filter::build_live_search_query;
mod chrome_shortcuts;
mod dialog_events;
pub(crate) mod diff_lsp_events;
#[cfg(test)]
mod e1_focus_tests;
#[cfg(test)]
mod e1_regression_tests;
#[cfg(test)]
mod e1_routing_tests;
mod explorer_filter;
pub(crate) mod explorer_view;
mod filter;
pub(crate) mod focus;
mod git_log_keys;
pub(crate) mod workbench_shortcuts;
pub(crate) mod ime;
pub(crate) mod keymap;
mod ime_area;
pub(crate) mod invalidation;
mod lsp_local;
mod notification_pointer;
mod overlay_dispatch;
mod pointer_bridge;
mod pointer_input;
mod pointer_terminal;
#[cfg(test)]
pub(crate) use self::pointer_terminal::handle_editor_secondary_target;
mod quick_open;
pub(crate) mod file_structure;
pub(crate) mod recent_files;
pub(crate) mod routing;
mod settings_search;
pub(crate) mod splitters;
pub(crate) mod tabs;
mod terminal;
#[cfg(test)]
mod tests_w6_focus;
#[cfg(test)]
mod tests_wp_h5;
mod topbar_menu_key;
mod vim;
mod wheel;
#[cfg(test)]
pub(crate) use self::dialog_events::dismiss_overlays;
pub(crate) use self::editor::{
    FindReplaceState, no_results_label as find_no_results_label, replace_all_with_state,
    replace_current_with_state, run_find_with_state,
};
pub(crate) use self::filter::reconcile_explorer_reveal;
pub(crate) use self::filter::restart_search;
use self::filter::{editor_owns_input, handle_async_wake};
pub(crate) use self::pointer_bridge::{PointerBridgeState, handle_event_with_ctx};
use super::controller::KodeWorkbench;
use super::messages::WorkbenchState;
use super::shell_state::{ActiveInput, PanelId};
use kpui::platform::PlatformEvent;

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const MOD_ALT: u16 = 4;
const MOD_META: u16 = 8;
const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_END: u32 = 0x23;
const VK_HOME: u32 = 0x24;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_B: u32 = 0x42;
const VK_J: u32 = 0x4A;
const VK_S: u32 = 0x53;
const VK_OEM_COMMA: u32 = 0xBC;
/// Applies platform event to workbench state and returns whether re-emit is required.
pub(super) fn handle_platform_event(state: &mut WorkbenchState, event: &PlatformEvent) -> bool {
    if matches!(
        event,
        PlatformEvent::KeyInput { .. } | PlatformEvent::TextInput { .. }
    ) {
        if matches!(event, PlatformEvent::KeyInput { pressed: true, .. }) {
            state.w10.tooltip.dismiss();
        }
        return routing::handle_platform_input(state, event);
    }
    let w10_idle =
        matches!(event, PlatformEvent::IdleTimeout | PlatformEvent::WakeRequested)
            && chrome_shortcuts::poll_w10_idle(state);
    if let Some(handled) = diff_lsp_events::try_handle_w9_event(state, None, event, false) {
        return handled || w10_idle;
    }
    handle_platform_event_without_w9(state, event) || w10_idle
}
/// Dispatches non-Wave-9 events (after W9 already ran once).
#[allow(
    clippy::too_many_lines,
    reason = "Flat platform event dispatch with topmost overlay gate"
)]
pub(super) fn handle_platform_event_without_w9(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> bool {
    if matches!(
        event,
        PlatformEvent::KeyInput { .. } | PlatformEvent::TextInput { .. }
    ) {
        return routing::handle_platform_input(state, event);
    }
    if let Some(handled) = overlay_dispatch::try_handle_topmost_overlay(state, event) {
        return handled;
    }
    if notification_pointer::escape_closes_drawer(state, event) {
        return true;
    }
    if let Some((rebuild, _)) = chrome_shortcuts::try_handle_w10_event(state, None, event) {
        return rebuild;
    }
    if let Some(handled) = ime::try_handle_ime_event(state, None, event) {
        return handled;
    }
    if let Some(handled) = dialog_events::try_handle_w8_event(state, event) {
        return handled;
    }
    if let Some(handled) = explorer_filter::try_handle_explorer_filter_event(state, event) {
        return handled;
    }
    match event {
        PlatformEvent::ClipboardText { window, text } => {
            editor::handle_clipboard_text(state, window.raw(), text)
        }
        PlatformEvent::ClipboardWriteResult { window, succeeded } => {
            editor::handle_clipboard_write_result(state, window.raw(), *succeeded)
        }
        PlatformEvent::Focused { focused: false, .. } => {
            state.shell.window_focused = false;
            state.shell.held_mods = 0;
            state.shell.w6.branch_alt_held = false;
            esc_double_shift::note_non_shift_activity(state);
            ime::clear_ime_state(state, None);
            let (w10_cancel, _) = chrome_shortcuts::cancel_w10_on_blur(state);
            editor::handle_focus_lost_auto_save(state);
            let _ = wheel::handle_pointer_lifecycle(state, event) || w10_cancel;
            true
        }
        PlatformEvent::PointerCaptureLost { .. } => {
            let (w10_cancel, _) = chrome_shortcuts::cancel_w10_on_blur(state);
            wheel::handle_pointer_lifecycle(state, event) || w10_cancel
        }
        PlatformEvent::Focused { focused: true, .. } => {
            state.shell.window_focused = true;
            let _ = wheel::handle_pointer_lifecycle(state, event);
            true
        }
        PlatformEvent::PointerMoved { .. } | PlatformEvent::PointerLeft { .. } => {
            wheel::handle_pointer_lifecycle(state, event)
        }
        PlatformEvent::PointerWheel { delta, .. } if !has_blocking_overlay(state) => {
            esc_double_shift::note_non_shift_activity(state);
            if tabs::try_scroll_tabbar(state, delta.x.0, delta.y.0) {
                return true;
            }
            wheel::handle_wheel_delta(state, delta.y.0)
        }
        PlatformEvent::WakeRequested | PlatformEvent::IdleTimeout => {
            diff_lsp_events::async_navigation::handle_wake(state)
        }
        _ => false,
    }
}

/// Returns whether the native close negotiation dialog currently owns topmost focus.
fn has_pending_close(state: &WorkbenchState) -> bool {
    state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.pending_close_report().is_some())
}

/// Returns whether the active document currently shows the Diff toolbar.
fn diff_toolbar_active(state: &WorkbenchState) -> bool {
    state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_diff_toolbar_active())
}

fn terminal_owns_input(state: &WorkbenchState) -> bool {
    state.shell.active_input == ActiveInput::Terminal
        && state
            .shell
            .is_panel_effectively_visible(PanelId::Terminal, diff_toolbar_active(state))
}

/// Returns whether any blocking modal or popup currently owns keyboard focus.
fn has_blocking_overlay(state: &WorkbenchState) -> bool {
    state.shell.settings_open
        || state.shell.open_popup.is_some()
        || state.shell.overflow_zone.is_some()
        || state.shell.new_entry_prompt.is_some()
        || state.shell.w6.quick_open.open
        || state.shell.w6.recent_files.open
        || state.shell.w6.file_structure.open
        || state.shell.w6.floating_picker.open
        || state.shell.w6.find_in_files_open
        || state.shell.w6.rebase_dialog.is_some()
        || state.shell.w6.tab_menu.is_open()
        || state.shell.w6.explorer_menu_target.is_some()
        || state.shell.w6.explorer_rename_prompt.is_some()
        || state.shell.w6.explorer_trash_confirm.is_some()
        || state.w10.shortcuts_modal.is_open()
        || state.w10.stripe_menu.is_open()
        || state.shell.plugin_gui.consent_dialog_open
        || has_pending_close(state)
}

/// Dispatches exact Ctrl-chord workbench shortcuts and suppresses trailing Win32 `WM_CHAR`.
fn handle_ctrl_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_S => {
            state.shell.suppress_ctrl_char = Some('s');
            with_notice(state, |c| c.execute_command("kode.save"))
        }
        VK_J => {
            state.shell.suppress_ctrl_char = Some('j');
            state.shell.open_popup = None;
            if state.shell.bottom.open
                && state.shell.bottom.active == PanelId::Terminal
                && let Ok(controller) = state.controller.try_borrow()
            {
                controller.detach_terminal_view();
            }
            state.shell.bottom.open = !state.shell.bottom.open;
            if state.shell.bottom.open && state.shell.bottom.active == PanelId::Terminal {
                let command = state.shell.settings.terminal_shell.command();
                super::sync_terminal_geometry_for_state(state);
                let _ = with_notice(state, |c| c.ensure_default_terminal(command));
                state.shell.active_input = ActiveInput::Terminal;
            }
            state.shell.reconcile_active_input();
            true
        }
        VK_B => {
            // `Ctrl+B` is the simple left-sidebar visibility toggle (distinct from the broader
            // three-state `Alt+1` panel toggle); it must remain reachable even while the editor
            // owns input, so it is dispatched here after editor-local chords decline it.
            state.shell.suppress_ctrl_char = Some('b');
            state.shell.open_popup = None;
            state.shell.left.open = !state.shell.left.open;
            state.shell.reconcile_active_input();
            true
        }
        _ => false,
    }
}

/// Runs one controller closure, recording any error inside `state.shell.notice`.
fn with_notice(
    state: &mut WorkbenchState,
    action: impl FnOnce(&mut KodeWorkbench) -> Result<(), String>,
) -> bool {
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut controller| action(&mut controller));
    if let Err(error) = result {
        state.shell.notice = Some(error);
    }
    true
}

/// Removes one character from the visible focused input field or editor buffer.
fn handle_backspace(state: &mut WorkbenchState) -> bool {
    let diff = diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    match state.shell.active_input {
        ActiveInput::Search
            if state
                .shell
                .is_panel_effectively_visible(PanelId::Search, diff) =>
        {
            let popped = state.shell.search_query.pop().is_some();
            if popped {
                restart_search(state);
            }
            popped
        }
        ActiveInput::Commit
            if state
                .shell
                .is_panel_effectively_visible(PanelId::Commit, diff) =>
        {
            state.shell.commit_composer.cancel_ai_on_edit();
            let before = state.shell.commit_composer.text().len();
            let _ = state.shell.commit_composer.input.handle_key(VK_BACK, 0, 0);
            state.shell.commit_message = state.shell.commit_composer.text().to_owned();
            let changed = state.shell.commit_message.len() != before;
            if changed {
                state
                    .amend_draft
                    .mark_draft_edited(&state.shell.commit_message);
            }
            changed
        }
        ActiveInput::Editor if editor_owns_input(state) => {
            let result = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_string())
                .and_then(|mut controller| controller.backspace_at_cursor());
            result.unwrap_or_else(|error| {
                state.shell.notice = Some(error);
                true
            })
        }
        _ => false,
    }
}

/// Handles Enter for Search execution, Commit newlines, or Editor newline transactions.
fn handle_enter(state: &mut WorkbenchState) -> bool {
    let diff = diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    match state.shell.active_input {
        ActiveInput::Search
            if state
                .shell
                .is_panel_effectively_visible(PanelId::Search, diff) =>
        {
            restart_search(state);
            true
        }
        ActiveInput::Commit
            if state
                .shell
                .is_panel_effectively_visible(PanelId::Commit, diff) =>
        {
            let _ = state.shell.commit_composer.push_text("\n", 0);
            state.shell.commit_message = state.shell.commit_composer.text().to_owned();
            state
                .amend_draft
                .mark_draft_edited(&state.shell.commit_message);
            true
        }
        ActiveInput::Editor if editor_owns_input(state) => editor::handle_editor_enter(state),
        _ => false,
    }
}

/// Indents (`shift == false`) or outdents (`shift == true`) inside the visible active Editor.
fn handle_tab(state: &mut WorkbenchState, shift: bool) -> bool {
    let diff = diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    if !editor_owns_input(state) {
        return false;
    }
    editor::handle_editor_tab(state, shift)
}
