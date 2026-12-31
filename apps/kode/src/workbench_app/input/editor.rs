// @author kongweiguang
#![deny(unsafe_code)]

//! Daily editor keybindings, clipboard bridge, inline find bar, Git log filter, and auto-save.

mod clipboard;
pub(crate) mod edit_entry;
mod find_replace;
mod find_replace_apply;
pub(crate) mod hover;
pub(crate) mod ime_clipboard_wire;
pub(crate) mod keys;
pub(crate) use self::keys as p7_keys;
pub(crate) mod pointer;
#[cfg(test)]
mod ergonomics_tests;
pub(crate) mod word_select;

pub(super) use self::clipboard::{handle_clipboard_text, handle_clipboard_write_result};
pub(crate) use self::edit_entry::{
    DocEdgeMove, LineEdgeMove, handle_editor_backspace, handle_editor_enter,
    handle_editor_line_edge, handle_editor_nav, handle_editor_tab, handle_editor_text_char,
};
pub(super) use self::edit_entry::{handle_focus_lost_auto_save, handle_prompt_key_down};
#[allow(
    unused_imports,
    reason = "Public-crate Wave 7B Find & Replace hooks wired by Integration Owner"
)]
pub(crate) use self::find_replace::{
    FindReplaceState, handle_find_replace_key, handle_find_replace_text, no_results_label,
    replace_all_with_state, replace_current_with_state, run_find_with_state,
};
#[cfg(test)]
pub(crate) use self::pointer::resolve_doc_byte;
#[allow(unused_imports, reason = "Public-crate Wave 7B pointer/IME hooks wired by Integration Owner")]
pub(crate) use self::pointer::{
    EditorPointerTarget, compute_ime_cursor_area, handle_horizontal_wheel,
    handle_ime_composition_change, handle_pointer_cancel_or_blur, handle_pointer_move,
    handle_pointer_up, resolve_pointer_target,
};
use kode_buffer::SearchDirection;
use kpui::platform::PlatformCommand;

use super::filter::editor_owns_input;
use super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME};
use super::{VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP, with_notice};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const VK_DELETE: u32 = 0x2E;
const VK_F3: u32 = 0x72;
const VK_A: u32 = 0x41;
const VK_C: u32 = 0x43;
const VK_D: u32 = 0x44;
const VK_F: u32 = 0x46;
const VK_H: u32 = 0x48;
const VK_N: u32 = 0x4E;
const VK_R: u32 = 0x52;
const VK_V: u32 = 0x56;
const VK_W: u32 = 0x57;
const VK_X: u32 = 0x58;
const VK_Y: u32 = 0x59;
const VK_Z: u32 = 0x5A;
const VK_OEM_2: u32 = 0xBF;

/// Routes editor `Ctrl`, `Ctrl+Shift`, `Alt`, `Shift+nav`, and `Delete` actions.
pub(super) fn handle_editor_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if exact_mods == MOD_CONTROL && virtual_key == VK_V {
        return handle_clipboard_ctrl_key(state, virtual_key);
    }
    if state.shell.active_input == ActiveInput::EditorFind {
        if state.shell.w6.find_replace.open && clipboard::editor_surface_is_active(state) {
            let mut find = std::mem::take(&mut state.shell.w6.find_replace);
            let handled = handle_find_replace_key(state, &mut find, virtual_key, exact_mods);
            find.sync_to_w6(state);
            state.shell.w6.find_replace = find;
            return Some(handled);
        }
        state.shell.w6.find_replace.close();
        state.shell.w6.close_find();
        state.shell.active_input = ActiveInput::Editor;
    }
    if state.shell.active_input == ActiveInput::GitLogFilter {
        return Some(handle_git_log_filter_key(state, virtual_key));
    }
    if exact_mods == MOD_CONTROL {
        return handle_ctrl_key(state, virtual_key);
    }
    if editor_owns_input(state)
        && let Some(handled) = p7_keys::handle_advanced_chord(state, virtual_key, exact_mods)
    {
        return Some(handled);
    }
    if exact_mods == (MOD_CONTROL | MOD_SHIFT)
        && editor_owns_input(state)
        && let Some(handled) = handle_ctrl_shift_nav(state, virtual_key)
    {
        return Some(handled);
    }
    if exact_mods == MOD_ALT && editor_owns_input(state) {
        return match virtual_key {
            VK_UP => Some(with_notice(state, |c| c.move_active_lines_up().map(|_| ()))),
            VK_DOWN => Some(with_notice(state, |c| c.move_active_lines_down().map(|_| ()))),
            VK_Z => Some(crate::workbench_app::messages::reduce_editor_settings::toggle_word_wrap_with_notice(state).map_or_else(|e| { state.shell.notice = Some(e); true }, |()| true)),
            _ => None,
        };
    }
    if exact_mods == MOD_SHIFT && editor_owns_input(state) {
        return handle_shift_nav(state, virtual_key);
    }
    if exact_mods == 0 && virtual_key == VK_DELETE && editor_owns_input(state) {
        return Some(edit_entry::handle_editor_delete(state));
    }
    if exact_mods == 0
        && virtual_key == VK_F3
        && state.shell.w6.find_open
        && clipboard::editor_surface_is_active(state)
    {
        return Some(run_find(state, SearchDirection::Forward));
    }
    if exact_mods == MOD_SHIFT
        && virtual_key == VK_F3
        && state.shell.w6.find_open
        && clipboard::editor_surface_is_active(state)
    {
        return Some(run_find(state, SearchDirection::Backward));
    }
    None
}

/// Handles Ctrl-chord editing and clipboard shortcuts without leaking into hidden buffers.
fn handle_ctrl_key(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    if let Some(handled) = handle_clipboard_ctrl_key(state, virtual_key) {
        return Some(handled);
    }
    if editor_owns_input(state)
        && let Some(handled) = handle_ctrl_nav(state, virtual_key)
    {
        return Some(handled);
    }
    match virtual_key {
        VK_F if clipboard::editor_surface_is_active(state) => {
            state.shell.suppress_ctrl_char = Some('f');
            open_find_with_selection(state, false);
            Some(true)
        }
        VK_R | VK_H if clipboard::editor_surface_is_active(state) => {
            state.shell.suppress_ctrl_char = Some(if virtual_key == VK_R { 'r' } else { 'h' });
            open_find_with_selection(state, true);
            Some(true)
        }
        VK_D if editor_owns_input(state) => Some(p7_keys::handle_ctrl_d(state)),
        VK_OEM_2 if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('/');
            if edit_entry::has_multi_cursors(state) {
                return Some(edit_entry::dispatch_multicursor_command(
                    state,
                    kode_editor::multicursor::MultiCursorCommand::ToggleLineComment,
                    edit_entry::McDispatchFlags::LITERAL_ATOMIC,
                ));
            }
            Some(with_notice(state, |c| {
                c.toggle_line_comment_active().map(|_| ())
            }))
        }
        0xDB if editor_owns_input(state) => Some(edit_entry::handle_indent_chord(state, true)),
        0xDD if editor_owns_input(state) => Some(edit_entry::handle_indent_chord(state, false)),
        0x55 if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('u');
            let undone = state
                .controller
                .try_borrow_mut()
                .ok()
                .and_then(|mut c| c.undo_cursor_mc_tuple());
            if let Some(proj) = undone {
                edit_entry::sync_mc_projection(state, proj);
                return Some(true);
            }
            Some(false)
        }
        VK_N => {
            state.shell.suppress_ctrl_char = Some('n');
            state.shell.active_input = ActiveInput::Editor;
            let handled = with_notice(state, KodeWorkbench::new_untitled);
            if handled {
                crate::workbench_app::controller::persist_default_session(state);
            }
            Some(handled)
        }
        VK_W if editor_owns_input(state) => Some(word_select::extend_selection_smart(state)),
        VK_Z if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('z');
            let handled = with_notice(state, |c| c.undo_active().map(|_| ()));
            if handled { edit_entry::sync_mc_from_controller(state); }
            Some(handled)
        }
        VK_Y if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('y');
            Some(edit_entry::handle_delete_line(state))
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
            if let Some(target) = clipboard::capture_paste_target(state) {
                if state.window_id.is_defined() {
                    if state.shell.w6.pending_paste.len() >= clipboard::MAX_PENDING_PASTES {
                        state.shell.notice = Some(crate::workbench_app::i18n::tr(
                            "editor-clipboard-queue-full",
                        ));
                        return Some(true);
                    }
                    let should_send = state.shell.w6.pending_paste.is_empty();
                    state.shell.w6.pending_paste.push_back(target);
                    if should_send {
                        state
                            .pending_commands
                            .push(PlatformCommand::RequestClipboardText {
                                window: state.window_id,
                            });
                    }
                }
                return Some(true);
            }
            Some(false)
        }
        VK_C if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('c');
            let mc_text = if edit_entry::has_multi_cursors(state) {
                state
                    .controller
                    .try_borrow()
                    .ok()
                    .and_then(|c| c.copy_multicursor_text())
            } else {
                None
            };
            if let Some(text) = mc_text {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text });
            } else if let Some((text, _)) = ime_clipboard_wire::smart_copy_or_cut(state, false) {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text });
            }
            Some(true)
        }
        VK_X if editor_owns_input(state) => {
            state.shell.suppress_ctrl_char = Some('x');
            let cut = state.controller.try_borrow().ok().and_then(|c| {
                let (view_id, revision) = c.active_document_identity()?;
                Some((view_id.raw(), revision))
            });
            if let (Some((view_raw, revision)), Some((text, Some((start, end))))) =
                (cut, ime_clipboard_wire::smart_copy_or_cut(state, true))
            {
                state.shell.w6.pending_cut = Some(
                    crate::workbench_app::shell_state::overlays::PendingCutTarget {
                        window_raw: state.window_id.raw(),
                        view_raw,
                        revision,
                        start,
                        end,
                    },
                );
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text });
            }
            Some(true)
        }
        _ => None,
    }
}

/// Extends editor selection on Shift+Arrow and Smart-Home/visual-End Shift+Home/End.
fn handle_shift_nav(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_UP => Some(handle_editor_nav(state, -1, 0, true)),
        VK_DOWN => Some(handle_editor_nav(state, 1, 0, true)),
        VK_LEFT => Some(handle_editor_nav(state, 0, -1, true)),
        VK_RIGHT => Some(handle_editor_nav(state, 0, 1, true)),
        VK_HOME => Some(handle_editor_line_edge(state, LineEdgeMove::ExtendHome)),
        VK_END => Some(handle_editor_line_edge(state, LineEdgeMove::ExtendEnd)),
        _ => None,
    }
}

/// Moves the caret to document edges or word boundaries on `Ctrl+Nav`.
fn handle_ctrl_nav(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_HOME => Some(edit_entry::handle_editor_doc_edge(state, DocEdgeMove::Start)),
        VK_END => Some(edit_entry::handle_editor_doc_edge(state, DocEdgeMove::End)),
        VK_LEFT => Some(word_select::move_cursor_by_word(state, word_select::WordMove::Prev)),
        VK_RIGHT => Some(word_select::move_cursor_by_word(state, word_select::WordMove::Next)),
        _ => None,
    }
}

/// Extends editor selection to document edges or word boundaries on `Ctrl+Shift+Nav`.
fn handle_ctrl_shift_nav(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_HOME => Some(edit_entry::handle_editor_doc_edge(state, DocEdgeMove::ExtendStart)),
        VK_END => Some(edit_entry::handle_editor_doc_edge(state, DocEdgeMove::ExtendEnd)),
        VK_LEFT => Some(word_select::move_cursor_by_word(state, word_select::WordMove::ExtendPrev)),
        VK_RIGHT => Some(word_select::move_cursor_by_word(state, word_select::WordMove::ExtendNext)),
        VK_W => Some(word_select::shrink_selection_smart(state)),
        _ => None,
    }
}

/// Handles text input for the inline editor Find & Replace bar and Git Log filter input.
pub(super) fn handle_aux_text_input(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    match state.shell.active_input {
        ActiveInput::EditorFind => {
            if !state.shell.w6.find_replace.open || !clipboard::editor_surface_is_active(state) {
                state.shell.w6.find_replace.close();
                state.shell.w6.close_find();
                state.shell.active_input = ActiveInput::Editor;
                return Some(false);
            }
            let mut find = std::mem::take(&mut state.shell.w6.find_replace);
            let handled = find_replace::handle_find_replace_text(state, &mut find, text);
            find.sync_to_w6(state);
            state.shell.w6.find_replace = find;
            Some(handled)
        }
        ActiveInput::GitLogFilter => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return Some(false);
            }
            if state.shell.branch_flow.w23.reflog_active {
                state.shell.branch_flow.w23.reflog_filter.push_str(&filtered);
                state.shell.branch_flow.w23.bump_rev();
                return Some(true);
            }
            state.shell.w6.git_log_query.push_str(&filtered);
            let query = state.shell.w6.git_log_query.clone();
            // Debounce keystrokes for 300ms instead of running synchronous `git log` per char.
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let _ = with_notice(state, |c| {
                let _ = c.git_log_mut().queue_text_filter(&query, now_ms);
                Ok(())
            });
            Some(true)
        }
        _ => None,
    }
}

/// Toggles the Git Log right-pane commit details pane between `Details` and `Files`.
pub(super) fn toggle_git_details_tab(state: &mut WorkbenchState) -> bool {
    with_notice(state, |c| {
        let _ = c.git_log_mut().toggle_details_tab();
        Ok(())
    })
}

/// Handles Backspace/Escape/Enter/Tab while the Git Log message/hash filter input is focused.
pub(super) fn handle_git_log_filter_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        super::VK_TAB
            if (state.shell.held_mods & (MOD_CONTROL | MOD_ALT | super::MOD_META)) == 0 =>
        {
            toggle_git_details_tab(state)
        }
        VK_ESCAPE => {
            state.shell.active_input = ActiveInput::Editor;
            true
        }
        VK_BACK => {
            if state.shell.branch_flow.w23.reflog_active {
                let popped = state.shell.branch_flow.w23.reflog_filter.pop().is_some();
                if popped {
                    state.shell.branch_flow.w23.bump_rev();
                }
                return popped;
            }
            let popped = state.shell.w6.git_log_query.pop().is_some();
            if popped {
                let query = state.shell.w6.git_log_query.clone();
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                return with_notice(state, |c| {
                    let _ = c.git_log_mut().queue_text_filter(&query, now_ms);
                    Ok(())
                });
            }
            false
        }
        VK_RETURN => {
            let query = state.shell.w6.git_log_query.clone();
            with_notice(state, |c| c.git_log_mut().flush_text_filter(&query))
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
    let view_state = controller.active_view_state();
    let from = match direction {
        SearchDirection::Forward => view_state
            .selection_range()
            .map_or(view_state.offset, |(_, end)| end),
        SearchDirection::Backward => view_state
            .selection_range()
            .map_or(view_state.offset, |(start, _)| start),
    };
    if let Some((start, end, idx, total)) =
        controller.find_in_active(&query, case_sensitive, from, direction)
    {
        controller.select_byte_range_centered_if_offscreen(start, end);
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        state.shell.w6.find_match_status = Some(format!("{}/{total}", idx + 1));
    } else {
        state.shell.w6.find_match_status = Some(no_results_label());
    }
    true
}

/// Forwards encoded VT key sequences to the active terminal PTY session.
pub(super) fn route_terminal_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> bool {
    if let Some(handled) =
        super::pointer_terminal::handle_terminal_chord(state, virtual_key, exact_mods)
    {
        return handled;
    }
    let Some(bytes) = super::terminal::encode_key(virtual_key, exact_mods) else {
        return false;
    };
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    let _ = controller.write_terminal_bytes(bytes);
    true
}

/// Opens inline Find or Replace, prefilling single-line selections or scoping multi-line selections.
fn open_find_with_selection(state: &mut WorkbenchState, replace_open: bool) {
    let mut find = std::mem::take(&mut state.shell.w6.find_replace);
    if replace_open {
        find.open_replace();
        find.focus_replace = true;
    } else {
        find.open_find();
    }
    let prefill = state.controller.try_borrow().ok().and_then(|c| {
        let scope = c.active_view_state().selection_range()?;
        let text = c.active_selected_text()?;
        (!text.is_empty()).then_some((text, scope))
    });
    if let Some((text, scope)) = prefill {
        find.prefill_from_selection(&text, scope);
    }
    if replace_open && !find.query.is_empty() {
        let _ = run_find_with_state(state, &mut find, SearchDirection::Forward);
    }
    find.sync_to_w6(state);
    state.shell.w6.find_replace = find;
    state.shell.active_input = ActiveInput::EditorFind;
}
