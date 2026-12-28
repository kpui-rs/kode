// @author kongweiguang

//! Normalized keyboard, wheel, text, and IME event routing for `WorkbenchApp`.

mod branch;
mod cursor_nav;
pub(crate) mod editor;
pub(crate) mod esc_double_shift;
pub(crate) use self::filter::build_live_search_query;
mod filter;
mod idea_shortcuts;
pub(crate) mod ime;
mod ime_area;
mod lsp_local;
mod notification_pointer;
mod pointer_bridge;
mod pointer_terminal;
mod quick_open;
pub(crate) mod splitters;
mod tabs;
mod terminal;
#[cfg(test)]
mod tests_wp_h5;
mod vim;
mod chrome_shortcuts;
mod dialog_events;
pub(crate) mod diff_lsp_events;
mod explorer_filter;
pub(crate) mod explorer_view;
mod overlay_dispatch;
mod wheel;
#[cfg(test)]
pub(crate) use self::dialog_events::dismiss_overlays;
pub(crate) use self::editor::{
    FindReplaceState, replace_all_with_state, replace_current_with_state, run_find_with_state,
};
pub(crate) use self::filter::reconcile_explorer_reveal;
use self::cursor_nav::{move_cursor, move_cursor_edge};
use self::filter::{
    editor_owns_input, handle_async_wake, handle_settings_search_key, handle_settings_search_text,
    is_blocked_editor_ctrl_key, is_single_control_char, is_suppressed_chord_text,
    normalize_multiline_text, restart_search,
};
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
const PAGE_STEP_LINES: i64 = 24;
const DEFAULT_TAB_SPACES: u8 = 4;
/// Applies platform event to workbench state and returns whether re-emit is required.
pub(super) fn handle_platform_event(state: &mut WorkbenchState, event: &PlatformEvent) -> bool {
    let w10_idle = matches!(event, PlatformEvent::IdleTimeout) && chrome_shortcuts::poll_w10_idle(state);
    if let Some(handled) = diff_lsp_events::try_handle_w9_event(state, None, event, false) { return handled || w10_idle; }
    handle_platform_event_without_w9(state, event) || w10_idle
}
/// Dispatches non-Wave-9 events (after W9 already ran once).
#[allow(clippy::too_many_lines, reason = "Flat platform event dispatch with topmost overlay gate")]
pub(super) fn handle_platform_event_without_w9(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> bool {
    if let Some(handled) = overlay_dispatch::try_handle_topmost_overlay(state, event) { return handled; }
    if notification_pointer::escape_closes_drawer(state, event) { return true; }
    if let Some((rebuild, _)) = chrome_shortcuts::try_handle_w10_event(state, None, event) { return rebuild; }
    if let Some(handled) = ime::try_handle_ime_event(state, None, event) { return handled; }
    if let Some(handled) = dialog_events::try_handle_w8_event(state, event) { return handled; }
    if let Some(handled) = explorer_filter::try_handle_explorer_filter_event(state, event) { return handled; }
    match event {
        PlatformEvent::KeyInput { virtual_key, pressed: true, modifiers, .. }
            if ime::ime_should_consume_key(state, *virtual_key, *modifiers) =>
        {
            false
        }
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            modifiers,
            ..
        } => {
            if esc_double_shift::handle_shift_key_event(
                state,
                *virtual_key,
                true,
                esc_double_shift::event_now_ms(),
            ) {
                return true;
            }
            let alt_changed =
                branch::sync_branch_alt_state(state, *virtual_key, true, *modifiers, MOD_ALT);
            handle_key_down(state, *virtual_key, *modifiers) || alt_changed
        }
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: false,
            modifiers,
            ..
        } => {
            let ds = esc_double_shift::handle_shift_key_event(
                state,
                *virtual_key,
                false,
                esc_double_shift::event_now_ms(),
            );
            let alt_changed =
                branch::sync_branch_alt_state(state, *virtual_key, false, *modifiers, MOD_ALT);
            ds || tabs::handle_tab_key_up(state, *virtual_key).unwrap_or(false) || alt_changed
        }
        PlatformEvent::TextInput { text, .. } => handle_text_input(state, text),
        PlatformEvent::ClipboardText { window, text } => {
            editor::handle_clipboard_text(state, window.raw(), text)
        }
        PlatformEvent::ClipboardWriteResult { window, succeeded } => {
            editor::handle_clipboard_write_result(state, window.raw(), *succeeded)
        }
        PlatformEvent::Focused { focused: false, .. } => {
            state.shell.window_focused = false;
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
        PlatformEvent::PointerMoved { .. }
        | PlatformEvent::PointerLeft { .. } => wheel::handle_pointer_lifecycle(state, event),
        PlatformEvent::PointerWheel { delta, .. } if !has_blocking_overlay(state) => {
            esc_double_shift::note_non_shift_activity(state);
            if tabs::try_scroll_tabbar(state, delta.x.0, delta.y.0) { return true; }
            wheel::handle_wheel_delta(state, delta.y.0)
        }
        PlatformEvent::WakeRequested | PlatformEvent::IdleTimeout => diff_lsp_events::async_navigation::handle_wake(state),
        _ => false,
    }
}

/// Returns whether the native close negotiation dialog currently owns topmost focus.
fn has_pending_close(state: &WorkbenchState) -> bool {
    state.controller.try_borrow().is_ok_and(|c| c.pending_close_report().is_some())
}

/// Returns whether the active document currently shows the Diff toolbar.
fn diff_toolbar_active(state: &WorkbenchState) -> bool {
    state.controller.try_borrow().is_ok_and(|c| c.is_diff_toolbar_active())
}

fn terminal_owns_input(state: &WorkbenchState) -> bool {
    state.shell.active_input == ActiveInput::Terminal
        && state.shell.is_panel_effectively_visible(PanelId::Terminal, diff_toolbar_active(state))
}

/// Returns whether any blocking modal or popup currently owns keyboard focus.
fn has_blocking_overlay(state: &WorkbenchState) -> bool {
    state.shell.settings_open
        || state.shell.open_popup.is_some()
        || state.shell.overflow_zone.is_some()
        || state.shell.new_entry_prompt.is_some()
        || state.shell.w6.quick_open.open
        || state.shell.w6.floating_picker.open
        || state.shell.w6.find_in_files_open
        || state.shell.w6.rebase_dialog.is_some()
        || state.shell.w6.tab_menu.is_open()        || state.shell.w6.explorer_menu_target.is_some()
        || state.shell.w6.explorer_rename_prompt.is_some()
        || state.shell.w6.explorer_trash_confirm.is_some()
        || state.w10.shortcuts_modal.is_open()
        || state.w10.stripe_menu.is_open()
        || state.shell.plugin_gui.consent_dialog_open
        || has_pending_close(state)
}

/// Routes modal input first (matching paint order), then shortcuts, then visible-field editing.
fn handle_key_down(state: &mut WorkbenchState, virtual_key: u32, modifiers: u16) -> bool {
    state.shell.suppress_ctrl_char = None;
    let exact_mods = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);

    // Close confirmation paints topmost and always takes precedence over every other modal.
    if has_pending_close(state) {
        if virtual_key == VK_ESCAPE
            && let Ok(mut controller) = state.controller.try_borrow_mut()
        {
            controller.cancel_pending_close();
            return true;
        }
        return false;
    }
    if state.shell.new_entry_prompt.is_some() {
        return editor::handle_prompt_key_down(state, virtual_key);
    }
    if branch::handle_branch_popup_key(state, virtual_key) {
        return true;
    }
    if let Some(handled) = tabs::handle_tab_key_down(state, virtual_key, exact_mods) {
        return handled;
    }
    if has_blocking_overlay(state) {
        if virtual_key == VK_ESCAPE {
            return esc_double_shift::dispatch_esc_priority(state);
        }
        if state.shell.settings_open
            && ((exact_mods == MOD_CONTROL && virtual_key == VK_OEM_COMMA)
                || (exact_mods == (MOD_CONTROL | MOD_ALT) && virtual_key == VK_S))
        {
            state.shell.settings_open = false;
            state.shell.suppress_ctrl_char = Some(if virtual_key == VK_S { 's' } else { ',' });
            return true;
        }
        return handle_settings_search_key(state, virtual_key);
    }
    if terminal_owns_input(state) && let Some(h) = pointer_terminal::handle_terminal_chord(state, virtual_key, exact_mods) { return h; }
    if branch::handle_git_shortcut(state, virtual_key, exact_mods, MOD_CONTROL, MOD_SHIFT) {
        return true;
    }
    if let Some(handled) = idea_shortcuts::try_handle_idea_shortcut(state, virtual_key, exact_mods) {
        return handled;
    }
    if let Some(handled) = vim::try_handle_vim_key(state, virtual_key, exact_mods) {
        return handled;
    }
    if exact_mods == MOD_CONTROL {
        return handle_ctrl_shortcut(state, virtual_key)
            || editor::handle_editor_key(state, virtual_key, exact_mods).unwrap_or_else(|| {
                !is_blocked_editor_ctrl_key(state, virtual_key)
                    && terminal_owns_input(state)
                    && editor::route_terminal_key(state, virtual_key, exact_mods)
            });
    }
    if terminal_owns_input(state) {
        return editor::route_terminal_key(state, virtual_key, exact_mods);
    }
    if let Some(handled) = explorer_view::handle_key(state, virtual_key, exact_mods) { return handled; }
    if let Some(handled) = editor::handle_editor_key(state, virtual_key, exact_mods) {
        return handled;
    }
    if exact_mods & (MOD_CONTROL | MOD_ALT | MOD_META) != 0 {
        return false;
    }
    match virtual_key {
        VK_ESCAPE => esc_double_shift::dispatch_esc_priority(state),
        VK_BACK => handle_backspace(state),
        VK_RETURN => handle_enter(state),
        VK_TAB => handle_tab(state),
        VK_UP => move_cursor(state, -1, 0),
        VK_DOWN => move_cursor(state, 1, 0),
        VK_LEFT => move_cursor(state, 0, -1),
        VK_RIGHT => move_cursor(state, 0, 1),
        VK_PRIOR => move_cursor(state, -PAGE_STEP_LINES, 0),
        VK_NEXT => move_cursor(state, PAGE_STEP_LINES, 0),
        VK_HOME => move_cursor_edge(state, false),
        VK_END => move_cursor_edge(state, true),
        _ => false,
    }
}

/// Dispatches exact Ctrl-chord workbench shortcuts and suppresses trailing Win32 `WM_CHAR`.
fn handle_ctrl_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_S => {
            state.shell.suppress_ctrl_char = Some('s');
            with_notice(state, |c| c.execute_command("kode.save"))
        }
        VK_OEM_COMMA => {
            state.shell.suppress_ctrl_char = Some(',');
            state.shell.open_popup = None;
            state.shell.overflow_zone = None;
            state.shell.settings_open = !state.shell.settings_open;
            state.shell.settings_category = 0;
            true
        }
        VK_B => {
            state.shell.suppress_ctrl_char = Some('b');
            state.shell.open_popup = None;
            state.shell.left.open = !state.shell.left.open;
            state.shell.reconcile_active_input();
            true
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
        ActiveInput::Commit if state.shell.is_panel_effectively_visible(PanelId::Commit, diff) => {
            state.shell.commit_composer.cancel_ai_on_edit();
            let before = state.shell.commit_composer.text().len();
            let _ = state.shell.commit_composer.input.handle_key(VK_BACK, 0, 0);
            state.shell.commit_message = state.shell.commit_composer.text().to_owned();
            let changed = state.shell.commit_message.len() != before;
            if changed { state.amend_draft.mark_draft_edited(&state.shell.commit_message); }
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
        ActiveInput::Commit if state.shell.is_panel_effectively_visible(PanelId::Commit, diff) => {
            let _ = state.shell.commit_composer.push_text("\n", 0);
            state.shell.commit_message = state.shell.commit_composer.text().to_owned();
            state.amend_draft.mark_draft_edited(&state.shell.commit_message);
            true
        }
        ActiveInput::Editor if editor_owns_input(state) => editor::handle_editor_enter(state),
        _ => false,
    }
}

/// Inserts tab indentation spaces inside the visible active Editor document.
fn handle_tab(state: &mut WorkbenchState) -> bool {
    let diff = diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    if !editor_owns_input(state) {
        return false;
    }
    let tab_spaces = match state.shell.settings.tab_size {
        2 => 2,
        8 => 8,
        _ => DEFAULT_TAB_SPACES,
    };
    with_notice(state, |c| c.insert_tab_at_cursor(tab_spaces))
}

/// Routes committed scalar text once while dropping Win32 translated control chars.
fn handle_text_input(state: &mut WorkbenchState, text: &str) -> bool {
    // Suppress trailing character event generated by a just-handled Ctrl chord (e.g. Ctrl+, / Ctrl+J).
    if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
        && is_suppressed_chord_text(text, suppressed)
    {
        return true;
    }
    // Single-character control inputs (\r, \n, \t, \x08, \x7f, etc.) are owned by KeyInput.
    if is_single_control_char(text) {
        return false;
    }

    // Close confirmation paints topmost and blocks text routed to underlying prompts or fields.
    if has_pending_close(state) {
        return false;
    }

    // Inline New File / New Folder prompt captures single-line text exclusively.
    if let Some(prompt) = state.shell.new_entry_prompt.as_mut() {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        prompt.error = None;
        prompt.input.push_str(&filtered);
        return true;
    }

    if branch::handle_branch_popup_text(state, text) {
        return true;
    }
    // Never leak text input underneath Settings, popups, or overflow menus.
    if has_blocking_overlay(state) {
        return handle_settings_search_text(state, text);
    }

    let diff = diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    if let Some(handled) = editor::handle_aux_text_input(state, text) {
        return handled;
    }
    let panel_vis = |p| state.shell.is_panel_effectively_visible(p, diff);
    match state.shell.active_input {
        ActiveInput::Terminal if panel_vis(PanelId::Terminal) => {
            pointer_terminal::handle_terminal_text_input(state, text)
        }
        ActiveInput::Search if panel_vis(PanelId::Search) => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() { return false; }
            state.shell.search_query.push_str(&filtered);
            restart_search(state);
            true
        }
        ActiveInput::Commit if panel_vis(PanelId::Commit) => {
            let filtered = normalize_multiline_text(text);
            if filtered.is_empty() { return false; }
            let _ = state.shell.commit_composer.push_text(&filtered, 0);
            state.shell.commit_message = state.shell.commit_composer.text().to_owned();
            state.amend_draft.mark_draft_edited(&state.shell.commit_message);
            true
        }
        ActiveInput::Editor if editor_owns_input(state) => {
            let filtered = normalize_multiline_text(text);
            if filtered.is_empty() { return false; }
            if let Some(handled) = vim::try_handle_vim_text(state, &filtered) {
                return handled;
            }
            with_notice(state, |c| c.insert_text_at_cursor(&filtered))
        }
        _ => false,
    }
}
