// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard, text, and click routing for the `Ctrl+E` two-column Recent Files popup.

use super::{
    MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE,
    VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_UP,
};
use crate::workbench_app::emit::overlays::recent_files::{
    MAX_VISIBLE_FILE_ROWS, RecentFilesAction, RecentFilesColumn, assemble_recent_entries,
};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

const VK_DELETE: u32 = 0x2E;
const VK_E: u32 = 0x45;

/// Opens the two-column `Recent Files` popup populated from live MRU order and open tabs.
pub(crate) fn open_recent_files(state: &mut WorkbenchState) {
    state.shell.close_popup();
    state.shell.overflow_zone = None;
    state.shell.w6.tab_menu.close();
    state.shell.w6.quick_open.close();
    let live_tabs = state.controller.try_borrow().ok().map_or_else(Vec::new, |c| {
        let active_vid = c.active_view_id();
        c.registry_view_ids()
            .into_iter()
            .filter_map(|vid| {
                let path = c.display_path_for_view(vid)?;
                Some((path, c.is_view_dirty(vid), Some(vid) == active_vid))
            })
            .collect()
    });
    let entries = assemble_recent_entries(state.shell.w6.quick_open.mru.ordered_files(), &live_tabs);
    state.shell.w6.recent_files.open_with_entries(entries);
}

/// Routes key-down events while the `Recent Files` popup is open without leaking shortcuts.
pub(crate) fn handle_recent_files_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    if !state.shell.w6.recent_files.open {
        return false;
    }
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if exact == MOD_CONTROL && virtual_key == VK_E {
        state.shell.suppress_ctrl_char = Some('e');
        if state.shell.w6.recent_files.active_column == RecentFilesColumn::Files {
            state.shell.w6.recent_files.move_selection(1);
        } else {
            state.shell.w6.recent_files.set_column(RecentFilesColumn::Files);
        }
        return true;
    }
    handle_recent_files_nav_key(state, virtual_key, exact);
    true
}

/// Applies navigation, filter editing, deletion, acceptance, and dismissal keys.
fn handle_recent_files_nav_key(state: &mut WorkbenchState, virtual_key: u32, exact: u16) {
    match virtual_key {
        VK_ESCAPE => state.shell.w6.recent_files.close(),
        VK_LEFT if exact == 0 => {
            state.shell.w6.recent_files.set_column(RecentFilesColumn::ToolWindows);
        }
        VK_RIGHT if exact == 0 => {
            state.shell.w6.recent_files.set_column(RecentFilesColumn::Files);
        }
        VK_UP => { state.shell.w6.recent_files.move_selection(-1); }
        VK_DOWN => { state.shell.w6.recent_files.move_selection(1); }
        VK_PRIOR => { state.shell.w6.recent_files.move_selection(-(MAX_VISIBLE_FILE_ROWS as isize)); }
        VK_NEXT => { state.shell.w6.recent_files.move_selection(MAX_VISIBLE_FILE_ROWS as isize); }
        VK_HOME if exact == 0 => { state.shell.w6.recent_files.select_edge(false); }
        VK_END if exact == 0 => { state.shell.w6.recent_files.select_edge(true); }
        VK_BACK => { state.shell.w6.recent_files.pop_char(); }
        VK_DELETE if exact == 0 => {
            if state.shell.w6.recent_files.active_column == RecentFilesColumn::Files
                && let Some(path) = state.shell.w6.recent_files.remove_selected_file()
            {
                state.shell.w6.quick_open.mru.remove_file(&path);
            }
        }
        VK_RETURN => accept_selected(state),
        _ => {}
    }
}

/// Routes printable text into the live type-to-filter box while ignoring the `Ctrl+E` chord char.
pub(crate) fn handle_recent_files_text(state: &mut WorkbenchState, text: &str) -> bool {
    if !state.shell.w6.recent_files.open {
        return false;
    }
    if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
        && super::filter::is_suppressed_chord_text(text, suppressed)
    {
        return true;
    }
    let _ = state.shell.w6.recent_files.push_text(text);
    true
}

/// Applies a mouse click action encoded with `RECENT_FILES_ACTION_TAG`.
pub(crate) fn apply_recent_files_action(state: &mut WorkbenchState, action: RecentFilesAction) {
    match action {
        RecentFilesAction::Dismiss => state.shell.w6.recent_files.close(),
        RecentFilesAction::ToggleEditedOnly => state.shell.w6.recent_files.toggle_edited_only(),
        RecentFilesAction::ClearQuery => state.shell.w6.recent_files.set_query(String::new()),
        RecentFilesAction::SelectTool(idx) => {
            state.shell.w6.recent_files.active_column = RecentFilesColumn::ToolWindows;
            state.shell.w6.recent_files.selected_tool = idx;
            accept_selected(state);
        }
        RecentFilesAction::SelectFile(idx) => {
            state.shell.w6.recent_files.active_column = RecentFilesColumn::Files;
            state.shell.w6.recent_files.selected_file = idx;
            accept_selected(state);
        }
    }
}

/// Opens the selected file or activates the selected tool window, then closes the dialog.
pub(crate) fn accept_selected(state: &mut WorkbenchState) {
    match state.shell.w6.recent_files.active_column {
        RecentFilesColumn::ToolWindows => {
            let Some(tool) = state.shell.w6.recent_files.selected_tool_entry() else {
                state.shell.w6.recent_files.close();
                return;
            };
            state.shell.w6.recent_files.close();
            state.shell.activate_panel(tool.panel);
            super::focus::focus_shell_panel(&mut state.shell, tool.panel);
            match tool.panel {
                PanelId::Search => state.shell.active_input = ActiveInput::Search,
                PanelId::Commit => state.shell.active_input = ActiveInput::Commit,
                PanelId::Terminal => {
                    let cmd = state.shell.settings.terminal_shell.command();
                    crate::workbench_app::sync_terminal_geometry_for_state(state);
                    if let Ok(mut c) = state.controller.try_borrow_mut() {
                        let _ = c.ensure_default_terminal(cmd);
                    }
                    state.shell.active_input = ActiveInput::Terminal;
                }
                PanelId::Git => {
                    if let Ok(mut c) = state.controller.try_borrow_mut() {
                        c.ensure_git_log_loaded();
                    }
                }
                PanelId::Project => state.shell.w6.explorer_tree_focused = true,
                _ => {}
            }
        }
        RecentFilesColumn::Files => {
            let Some(path) = state.shell.w6.recent_files.selected_file_path() else {
                state.shell.w6.recent_files.close();
                return;
            };
            state.shell.w6.recent_files.close();
            crate::workbench_app::messages::search_quick_open::record_current_nav_origin(state);
            state.shell.w6.quick_open.mru.record_file(&path);
            state.shell.preview_active = false;
            state.shell.active_input = ActiveInput::Editor;
            let mut active_raw = None;
            let res = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())
                .and_then(|mut c| {
                    c.open_file(&path)?;
                    active_raw = c.active_view_id().map(kode_core::services::ViewId::raw);
                    Ok(())
                });
            match res {
                Ok(()) => {
                    state.shell.w6.tabs_ui.reveal_active_tab(active_raw);
                    crate::workbench_app::messages::explorer_click::auto_reveal_active_file(state);
                    crate::workbench_app::messages::search_quick_open::record_post_nav_location(state);
                }
                Err(err) => state.shell.notice = Some(err),
            }
        }
    }
}

#[cfg(test)]
#[path = "recent_files/tests.rs"]
mod tests;
