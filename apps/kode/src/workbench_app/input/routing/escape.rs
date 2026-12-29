// @author kongweiguang
#![deny(unsafe_code)]

//! Layered `Escape` unwinding including complete `SelectionSet` multi-cursor cleanup.

use super::super::VK_ESCAPE;
use super::super::overlay_dispatch::{TopmostOverlay, dismiss_overlay, resolve_topmost};
use super::route_terminal_key;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// Handles Esc unwinding one layer at a time without ever stealing terminal Esc.
pub(crate) fn handle_escape(state: &mut WorkbenchState) -> bool {
    if state.ime_composing {
        return false;
    }
    // Completion unwinds before ordinary popups, while LSP pickers stacked above completion dismiss first.
    let top = resolve_topmost(state);
    if top.is_none()
        && state.shell.active_input == ActiveInput::Terminal
        && super::super::terminal_owns_input(state)
    {
        return route_terminal_key(state, VK_ESCAPE, 0);
    }
    if state.lsp_bridge.completion().is_open()
        && !matches!(
            top,
            Some(
                TopmostOverlay::LspWorkspaceSymbols
                    | TopmostOverlay::LspCodeActions
                    | TopmostOverlay::LspPeek
            )
        )
    {
        state.lsp_bridge.request_completion(Vec::new());
        return true;
    }
    if let Some(overlay) = top {
        return dismiss_overlay(state, overlay);
    }
    // Notifications drawer sits above the base workspace but below modals; dismiss it last.
    if super::super::notification_pointer::close_drawer(state) {
        return true;
    }
    // Transient find/search selection bar closes before editor selection/multi-cursor.
    if state.shell.w6.find_replace.open || state.shell.w6.find_open {
        state.shell.w6.find_replace.close();
        state.shell.w6.close_find();
        state.shell.active_input = ActiveInput::Editor;
        return true;
    }
    if state.shell.w6.find_in_files_open {
        state.shell.w6.find_in_files_open = false;
        return true;
    }
    if unwind_multicursor_or_panel_focus(state) {
        return true;
    }
    if super::super::filter::editor_owns_input(state)
        && let Some(handled) = super::super::vim::try_handle_vim_key(state, VK_ESCAPE, 0)
    {
        return handled;
    }
    if super::super::dialog_events::dismiss_overlays(state) {
        return true;
    }
    if super::super::esc_double_shift::dispatch_esc_priority(state) {
        return true;
    }
    false
}

/// Collapses multi-cursor selection, explorer filter, panel focus, or git refs filter on `Esc`.
fn unwind_multicursor_or_panel_focus(state: &mut WorkbenchState) -> bool {
    if state.shell.w6.multi_cursor_count > 1
        || !state.shell.w6.editor_extra_carets.is_empty()
        || !state.shell.w6.editor_extra_selections.is_empty()
    {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            let _ = c.collapse_multicursor_mc();
            let offset = c.active_view_state().offset;
            c.select_byte_range(offset, offset);
        }
        state.shell.w6.multi_cursor_count = 1;
        state.shell.w6.editor_extra_carets.clear();
        state.shell.w6.editor_extra_selections.clear();
        return true;
    }
    if state.shell.w6.explorer_filter_focused || state.shell.w6.explorer_filter_open {
        state.shell.w6.close_explorer_filter();
        return true;
    }
    if state.shell.active_input != ActiveInput::Editor
        || state.shell.w6.explorer_tree_focused
        || state.shell.panel_focus.is_some()
    {
        state.shell.w6.explorer_tree_focused = false;
        state.shell.panel_focus = None;
        state.shell.active_input = ActiveInput::Editor;
        return true;
    }
    if state.shell.w6.git_log_refs_filter_focused {
        state.shell.w6.close_git_log_refs_filter();
        return true;
    }
    false
}
