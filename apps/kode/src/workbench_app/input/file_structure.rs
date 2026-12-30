// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard, text, and click routing for the `Ctrl+F12` Quick File Structure popup.

use super::{
    MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
    VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP,
};
use crate::workbench_app::emit::overlays::file_structure::{
    FileStructureAction, MAX_VISIBLE_SYMBOL_ROWS, entries_from_outline_symbols,
    flatten_lsp_entries,
};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

pub(crate) const VK_F12: u32 = 0x7B;

/// Opens the `Ctrl+F12` File Structure popup populated from LSP or local outline symbols.
pub(crate) fn open_file_structure(state: &mut WorkbenchState) {
    state.shell.close_popup();
    state.shell.overflow_zone = None;
    state.shell.w6.tab_menu.close();
    state.shell.w6.quick_open.close();
    state.shell.w6.recent_files.close();

    let (file_name, cursor_line, local_symbols) = state.controller.try_borrow().ok().map_or_else(
        || ("Untitled".to_owned(), 1, Vec::new()),
        |c| {
            let rel = c.active_relative_path();
            let name = rel
                .rsplit(['/', '\\'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("Untitled")
                .to_owned();
            (name, c.cursor_line_1based() as u64, c.active_outline_symbols())
        },
    );
    let lsp_symbols = &state.lsp_bridge.intel().document_symbols;
    let (badge, entries) = if !lsp_symbols.is_empty() {
        ("LSP", flatten_lsp_entries(lsp_symbols))
    } else {
        ("AST", entries_from_outline_symbols(&local_symbols))
    };
    let sort_alpha = state.shell.w6.outline_sort_alpha;
    state
        .shell
        .w6
        .file_structure
        .open_with_symbols(file_name, badge, entries, cursor_line, sort_alpha);
}

/// Routes key-down events while the File Structure popup is open without trapping shortcuts.
pub(crate) fn handle_file_structure_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    if !state.shell.w6.file_structure.open {
        return false;
    }
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if exact == MOD_CONTROL && virtual_key == VK_F12 {
        state.shell.w6.file_structure.close();
        return true;
    }
    match virtual_key {
        VK_ESCAPE => state.shell.w6.file_structure.close(),
        VK_UP => {
            state.shell.w6.file_structure.move_selection(-1);
        }
        VK_DOWN => {
            state.shell.w6.file_structure.move_selection(1);
        }
        VK_PRIOR => {
            state
                .shell
                .w6
                .file_structure
                .move_selection(-(MAX_VISIBLE_SYMBOL_ROWS as isize));
        }
        VK_NEXT => {
            state
                .shell
                .w6
                .file_structure
                .move_selection(MAX_VISIBLE_SYMBOL_ROWS as isize);
        }
        VK_HOME if exact == 0 => {
            state.shell.w6.file_structure.select_edge(false);
        }
        VK_END if exact == 0 => {
            state.shell.w6.file_structure.select_edge(true);
        }
        VK_BACK => {
            state.shell.w6.file_structure.pop_char();
        }
        VK_RETURN => accept_selected(state),
        _ => {}
    }
    true
}

/// Routes printable text into the live symbol filter input.
pub(crate) fn handle_file_structure_text(state: &mut WorkbenchState, text: &str) -> bool {
    if !state.shell.w6.file_structure.open {
        return false;
    }
    let _ = state.shell.w6.file_structure.push_text(text);
    true
}

/// Applies a mouse click action encoded with `FILE_STRUCTURE_ACTION_TAG`.
pub(crate) fn apply_file_structure_action(
    state: &mut WorkbenchState,
    action: FileStructureAction,
) {
    match action {
        FileStructureAction::Dismiss => state.shell.w6.file_structure.close(),
        FileStructureAction::ClearQuery => {
            state.shell.w6.file_structure.set_query(String::new());
        }
        FileStructureAction::ToggleSort => {
            state.shell.w6.file_structure.toggle_sort();
            state.shell.w6.outline_sort_alpha = state.shell.w6.file_structure.sort_alpha;
        }
        FileStructureAction::SelectRow(idx) => {
            state.shell.w6.file_structure.selected = idx;
            accept_selected(state);
        }
    }
}

/// Jumps the active editor to the selected symbol line, centers the viewport, and closes.
pub(crate) fn accept_selected(state: &mut WorkbenchState) {
    let Some(entry) = state.shell.w6.file_structure.selected_entry() else {
        state.shell.w6.file_structure.close();
        return;
    };
    state.shell.w6.file_structure.close();
    crate::workbench_app::messages::search_quick_open::record_current_nav_origin(state);
    state.shell.active_input = ActiveInput::Editor;
    let mut next_scroll = state.shell.editor_scroll_line;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.jump_to_line_col_centered(entry.line.saturating_sub(1), entry.col.saturating_sub(1));
        next_scroll = c.active_view_state().scroll_line;
    }
    state.shell.editor_scroll_line = next_scroll;
    crate::workbench_app::messages::search_quick_open::record_post_nav_location(state);
}

#[cfg(test)]
#[path = "file_structure/tests.rs"]
mod tests;
