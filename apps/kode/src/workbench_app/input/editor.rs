// @author kongweiguang
#![deny(unsafe_code)]

//! Daily editor keybindings, clipboard bridge, inline find bar, Git log filter, and auto-save.

use kode_buffer::SearchDirection;
use kpui::platform::PlatformCommand;

use super::filter::{editor_owns_input, normalize_multiline_text};
use super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME};
use super::{VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP, with_notice};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const VK_DELETE: u32 = 0x2E;
const VK_F3: u32 = 0x72;
const VK_A: u32 = 0x41;
const VK_C: u32 = 0x43;
const VK_F: u32 = 0x46;
const VK_N: u32 = 0x4E;
const VK_V: u32 = 0x56;
const VK_W: u32 = 0x57;
const VK_X: u32 = 0x58;
const VK_Y: u32 = 0x59;
const VK_Z: u32 = 0x5A;

/// Routes editor `Ctrl`, `Ctrl+Shift`, `Alt`, `Shift+nav`, and `Delete` actions.
pub(super) fn handle_editor_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if state.shell.active_input == ActiveInput::EditorFind {
        return Some(handle_find_bar_key(state, virtual_key, exact_mods));
    }
    if state.shell.active_input == ActiveInput::GitLogFilter {
        return Some(handle_git_log_filter_key(state, virtual_key));
    }
    if exact_mods == MOD_CONTROL {
        return handle_ctrl_key(state, virtual_key);
    }
    if exact_mods == (MOD_CONTROL | MOD_SHIFT) && virtual_key == VK_Z && editor_owns_input(state) {
        state.shell.suppress_ctrl_char = Some('z');
        return Some(with_notice(state, |c| c.redo_active().map(|_| ())));
    }
    if exact_mods == MOD_ALT && editor_owns_input(state) {
        return match virtual_key {
            VK_UP => Some(with_notice(state, |c| c.move_active_lines_up().map(|_| ()))),
            VK_DOWN => Some(with_notice(state, |c| {
                c.move_active_lines_down().map(|_| ())
            })),
            _ => None,
        };
    }
    if exact_mods == MOD_SHIFT && editor_owns_input(state) {
        return handle_shift_nav(state, virtual_key);
    }
    if exact_mods == 0 && virtual_key == VK_DELETE && editor_owns_input(state) {
        return Some(with_notice(state, |c| {
            c.delete_forward_at_cursor().map(|_| ())
        }));
    }
    if exact_mods == 0 && virtual_key == VK_F3 && state.shell.w6.find_open {
        return Some(run_find(state, SearchDirection::Forward));
    }
    if exact_mods == MOD_SHIFT && virtual_key == VK_F3 && state.shell.w6.find_open {
        return Some(run_find(state, SearchDirection::Backward));
    }
    None
}

/// Handles Ctrl-chord editing and clipboard shortcuts without leaking into hidden buffers.
fn handle_ctrl_key(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    if let Some(handled) = handle_clipboard_ctrl_key(state, virtual_key) {
        return Some(handled);
    }
    match virtual_key {
        VK_F if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('f');
            state.shell.w6.find_open = true;
            state.shell.active_input = ActiveInput::EditorFind;
            Some(true)
        }
        VK_N => {
            state.shell.suppress_ctrl_char = Some('n');
            state.shell.active_input = ActiveInput::Editor;
            Some(with_notice(state, KodeWorkbench::new_untitled))
        }
        VK_W => {
            state.shell.suppress_ctrl_char = Some('w');
            let active_view = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_view_id());
            if let Some(view_id) = active_view {
                return Some(with_notice(state, |c| c.close_view(view_id)));
            }
            Some(false)
        }
        VK_Z if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('z');
            Some(with_notice(state, |c| c.undo_active().map(|_| ())))
        }
        VK_Y if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('y');
            Some(with_notice(state, |c| c.redo_active().map(|_| ())))
        }
        VK_A if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('a');
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.select_all_active();
            }
            Some(true)
        }
        _ => None,
    }
}

/// Handles `Ctrl+C`, `Ctrl+X`, and `Ctrl+V` clipboard chords for active sinks.
fn handle_clipboard_ctrl_key(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_V => {
            state.shell.suppress_ctrl_char = Some('v');
            if state.shell.active_input == ActiveInput::Terminal || editor_owns_input(state) {
                if state.window_id.is_defined() {
                    state
                        .pending_commands
                        .push(PlatformCommand::RequestClipboardText {
                            window: state.window_id,
                        });
                }
                return Some(true);
            }
            Some(false)
        }
        VK_C if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('c');
            if let Some(text) = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_selected_text())
            {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text });
            }
            Some(true)
        }
        VK_X if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('x');
            let selected = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_selected_text());
            if let Some(text) = selected {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text });
                return Some(with_notice(state, |c| {
                    c.delete_forward_at_cursor().map(|_| ())
                }));
            }
            Some(true)
        }
        _ => None,
    }
}

/// Extends editor selection on Shift+Arrow and Shift+Home/End.
fn handle_shift_nav(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    let (dl, dc) = match virtual_key {
        VK_UP => (-1, 0),
        VK_DOWN => (1, 0),
        VK_LEFT => (0, -1),
        VK_RIGHT => (0, 1),
        VK_HOME => (0, -4096),
        VK_END => (0, 4096),
        _ => return None,
    };
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return Some(false);
    };
    controller.extend_cursor_selection(dl, dc);
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    Some(true)
}

/// Routes keyboard events while the inline editor Find bar is focused.
fn handle_find_bar_key(state: &mut WorkbenchState, virtual_key: u32, exact_mods: u16) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            state.shell.w6.find_open = false;
            state.shell.w6.find_match_status = None;
            state.shell.active_input = ActiveInput::Editor;
            true
        }
        VK_BACK => {
            let popped = state.shell.w6.find_query.pop().is_some();
            if popped {
                let _ = run_find(state, SearchDirection::Forward);
            }
            popped
        }
        VK_RETURN | VK_F3 => {
            let dir = if exact_mods == MOD_SHIFT {
                SearchDirection::Backward
            } else {
                SearchDirection::Forward
            };
            run_find(state, dir)
        }
        _ => false,
    }
}

/// Handles text input for the inline editor Find bar and Git Log filter input.
pub(super) fn handle_aux_text_input(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    match state.shell.active_input {
        ActiveInput::EditorFind => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return Some(false);
            }
            state.shell.w6.find_query.push_str(&filtered);
            Some(run_find(state, SearchDirection::Forward))
        }
        ActiveInput::GitLogFilter => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return Some(false);
            }
            state.shell.w6.git_log_query.push_str(&filtered);
            let query = state.shell.w6.git_log_query.clone();
            Some(with_notice(state, |c| {
                c.git_log_mut().set_text_filter(&query)
            }))
        }
        _ => None,
    }
}

/// Handles Backspace/Escape/Enter while the Git Log message/hash filter input is focused.
fn handle_git_log_filter_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            state.shell.active_input = ActiveInput::Editor;
            true
        }
        VK_BACK => {
            let popped = state.shell.w6.git_log_query.pop().is_some();
            if popped {
                let query = state.shell.w6.git_log_query.clone();
                return with_notice(state, |c| c.git_log_mut().set_text_filter(&query));
            }
            false
        }
        VK_RETURN => {
            let query = state.shell.w6.git_log_query.clone();
            with_notice(state, |c| c.git_log_mut().set_text_filter(&query))
        }
        _ => false,
    }
}

/// Executes one bounded find query inside the active document and selects the match.
fn run_find(state: &mut WorkbenchState, direction: SearchDirection) -> bool {
    let query = state.shell.w6.find_query.clone();
    if query.is_empty() {
        state.shell.w6.find_match_status = None;
        return true;
    }
    let case_sensitive = state.shell.w6.find_case_sensitive;
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let from = match direction {
        SearchDirection::Forward => controller.active_view_state().offset.saturating_add(1),
        SearchDirection::Backward => controller.active_view_state().offset,
    };
    if let Some((start, end, idx, total)) =
        controller.find_in_active(&query, case_sensitive, from, direction)
    {
        controller.select_byte_range(start, end);
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        state.shell.w6.find_match_status = Some(format!("{}/{total}", idx + 1));
    } else {
        state.shell.w6.find_match_status = Some("0/0".to_string());
    }
    true
}

/// Routes pasted clipboard text to whichever input sink currently owns focus.
pub(super) fn handle_clipboard_text(state: &mut WorkbenchState, text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    match state.shell.active_input {
        ActiveInput::Terminal => {
            if let Ok(controller) = state.controller.try_borrow() {
                controller.paste_terminal_async(text.to_string());
            }
            true
        }
        ActiveInput::Editor if editor_owns_input(state) => {
            let normalized = normalize_multiline_text(text);
            if normalized.is_empty() {
                return false;
            }
            with_notice(state, |c| c.replace_selection_or_insert(&normalized))
        }
        ActiveInput::EditorFind => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return false;
            }
            state.shell.w6.find_query.push_str(&filtered);
            run_find(state, SearchDirection::Forward)
        }
        ActiveInput::GitLogFilter => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return false;
            }
            state.shell.w6.git_log_query.push_str(&filtered);
            let query = state.shell.w6.git_log_query.clone();
            with_notice(state, |c| c.git_log_mut().set_text_filter(&query))
        }
        ActiveInput::Commit => {
            let normalized = normalize_multiline_text(text);
            if normalized.is_empty() {
                return false;
            }
            state.shell.commit_message.push_str(&normalized);
            true
        }
        ActiveInput::Search => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return false;
            }
            state.shell.search_query.push_str(&filtered);
            super::restart_search(state);
            true
        }
        _ => false,
    }
}

/// Triggers silent file-backed auto-save when the window loses focus and `files.autoSave` is on.
pub(super) fn handle_focus_lost_auto_save(state: &mut WorkbenchState) {
    if !state.shell.settings.auto_save {
        return;
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let _ = controller.auto_save_dirty_file_backed();
    }
}

/// Forwards encoded VT key sequences to the active terminal PTY session.
pub(super) fn route_terminal_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> bool {
    let Some(bytes) = super::terminal::encode_key(virtual_key, exact_mods) else {
        return false;
    };
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    let _ = controller.write_terminal_bytes(bytes);
    true
}

/// Handles Escape, Backspace, and Enter inside the inline New File / New Folder prompt.
pub(super) fn handle_prompt_key_down(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            state.shell.new_entry_prompt = None;
            true
        }
        VK_BACK => {
            if let Some(prompt) = state.shell.new_entry_prompt.as_mut() {
                prompt.error = None;
                return prompt.input.pop().is_some();
            }
            false
        }
        VK_RETURN => {
            let Some(prompt) = state.shell.new_entry_prompt.clone() else {
                return false;
            };
            let result = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_string())
                .and_then(|mut c| c.create_entry(&prompt.base_dir, &prompt.input, prompt.is_dir));
            match result {
                Ok(_) => {
                    state.shell.new_entry_prompt = None;
                    state.shell.active_input = ActiveInput::Editor;
                }
                Err(error) => {
                    if let Some(active) = state.shell.new_entry_prompt.as_mut() {
                        active.error = Some(error);
                    }
                }
            }
            true
        }
        _ => false,
    }
}
