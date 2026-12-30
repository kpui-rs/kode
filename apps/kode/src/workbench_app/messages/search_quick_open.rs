// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 8 reducer handlers for Project Switcher, Quick Open, Tab Context Menu, and Split groups.

use kode_core::i18n::ArgValue;
use kpui::platform::PlatformCommand;

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::emit::editor::tab_menu::TabContextMenuAction;
use crate::workbench_app::emit::overlays::project_switcher::open_folder_dialog_command;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::quick_open::{QuickOpenAccept, QuickOpenAction, QuickOpenMode};
use crate::workbench_app::shell_state::ActiveInput;

/// Handles Wave 8 commands returning `Ok(None)` when consumed or `Ok(Some(msg))` when unhandled.
#[allow(
    clippy::too_many_lines,
    reason = "Flat exhaustive dispatch across Wave 8 reducer commands"
)]
pub(super) fn try_reduce_w8(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<Option<WorkbenchMsg>, String> {
    match message {
        WorkbenchMsg::OpenFolderDialog => {
            state.shell.close_popup();
            if state.window_id.is_defined() {
                let req_id = state.shell.w6.folder_dialog_req_id.wrapping_add(1).max(1);
                state.shell.w6.folder_dialog_req_id = req_id;
                state
                    .pending_commands
                    .push(open_folder_dialog_command(state.window_id, req_id));
            }
            Ok(None)
        }
        WorkbenchMsg::SelectRecentWorkspace(path_id) => {
            state.shell.close_popup();
            let path = state
                .paths
                .try_borrow()
                .ok()
                .and_then(|p| p.get(path_id).map(str::to_owned));
            let Some(path) = path else {
                return Ok(None);
            };
            let (ws_gen, title) = {
                let mut controller = super::reduce::controller_mut(state)?;
                controller.switch_workspace_root(std::path::Path::new(&path))?;
                (controller.workspace_gen(), controller.workspace_title())
            };
            sync_quick_open_after_workspace_switch(state, ws_gen, &title);
            Ok(None)
        }
        WorkbenchMsg::OpenQuickOpen(mode_raw) => {
            let mode = QuickOpenMode::ALL
                .get(mode_raw as usize)
                .copied()
                .unwrap_or(QuickOpenMode::Files);
            open_quick_open(state, mode);
            Ok(None)
        }
        WorkbenchMsg::QuickOpenAcceptRow(index) => {
            if let Some(action) =
                crate::workbench_app::emit::overlays::recent_files::RecentFilesAction::decode(
                    index as u64,
                )
            {
                crate::workbench_app::input::recent_files::apply_recent_files_action(state, action);
                return Ok(None);
            }
            if let Some(action) =
                crate::workbench_app::emit::overlays::file_structure::FileStructureAction::decode(
                    index as u64,
                )
            {
                crate::workbench_app::input::file_structure::apply_file_structure_action(
                    state, action,
                );
                return Ok(None);
            }
            state.shell.w6.quick_open.selected = index;
            if let Some(accepted) = state.shell.w6.quick_open.accept_selected() {
                apply_quick_open_accept(state, accepted)?;
            }
            Ok(None)
        }
        WorkbenchMsg::TabContextAction(action_raw) => {
            let Some(action) = TabContextMenuAction::from_raw(action_raw) else {
                return Ok(None);
            };
            reduce_tab_context_action(state, action)?;
            Ok(None)
        }
        WorkbenchMsg::SearchToggleFilter => {
            state.shell.w6.search_view.filters.open = !state.shell.w6.search_view.filters.open;
            Ok(None)
        }
        WorkbenchMsg::SearchToggleReplace => {
            state.shell.w6.search_view.replace.expanded =
                !state.shell.w6.search_view.replace.expanded;
            Ok(None)
        }
        WorkbenchMsg::SearchToggleFileCollapse(path_id) => {
            if let Ok(paths) = state.paths.try_borrow()
                && let Some(path) = paths.get(path_id)
            {
                state.shell.w6.search_view.tree.toggle_file(path);
            }
            Ok(None)
        }
        WorkbenchMsg::OpenExplorerMenu(path_id) => {
            let path = state.paths.try_borrow().ok().and_then(|p| p.get(path_id).map(str::to_owned));
            let anchor = state.shell.w6.last_pointer_pos.map(|p| (p.x.0, p.y.0));
            state.shell.close_popup();
            state.shell.overflow_zone = None;
            state.shell.w6.tab_menu.close();
            state.shell.w6.explorer_menu_anchor = path.as_ref().and(anchor);
            state.shell.w6.explorer_menu_target = path;
            Ok(None)
        }
        WorkbenchMsg::OpenTabMenu(view_id) => {
            open_tab_context_menu(state, view_id);
            Ok(None)
        }
        WorkbenchMsg::FocusSplitGroup(group_raw) => {
            if let Some(group) =
                crate::workbench_app::controller::split_groups::EditorGroupId::from_raw(group_raw)
            {
                state.shell.active_input = ActiveInput::Editor;
                super::reduce::with_controller(state, |c| c.focus_split_group(group))?;
            }
            Ok(None)
        }
        WorkbenchMsg::CloseOverlays => {
            state.shell.w6.tab_menu.close();
            state.shell.w6.tabs_ui.cancel_mru_overlay();
            state.shell.w6.tabs_ui.rename = None;
            state.shell.w6.explorer_menu_anchor = None;
            state.shell.w6.explorer_menu_target = None;
            state.shell.w6.explorer_rename_prompt = None;
            state.shell.w6.explorer_trash_confirm = None;
            state.shell.w6.quick_open.close();
            state.shell.w6.recent_files.close();
            state.shell.w6.file_structure.close();
            state.shell.w6.floating_picker.recorder.active = false;
            state.shell.w6.floating_picker.open = false;
            state.shell.w6.find_in_files_open = false;
            state.shell.w6.rebase_dialog = None;
            Ok(Some(WorkbenchMsg::CloseOverlays))
        }
        other => super::explorer_tabs_ops::try_reduce_w8_ops(state, other),
    }
}

/// Opens the unified Quick Open modal pre-populated with live workspace/document metadata.
pub(crate) fn open_quick_open(state: &mut WorkbenchState, mode: QuickOpenMode) {
    state.shell.close_popup();
    state.shell.overflow_zone = None;
    super::settings_h3::settings_draft::close_if_open(state);
    super::chrome_layout::sync_quick_open_keymap(state);
    if let Ok(controller) = state.controller.try_borrow() {
        let qo = &mut state.shell.w6.quick_open;
        qo.set_workspace_gen(controller.workspace_gen());
        if let Some(tab) = controller.active_tab() {
            // Bound preview reads to 256 KiB so Quick Open never materializes multi-megabyte files.
            let source = tab
                .buffer()
                .read_bounded_text_window(
                    kode_buffer::ByteOffset::ZERO,
                    kode_buffer::MAX_BOUNDED_WINDOW_BYTES,
                )
                .unwrap_or_default();
            qo.set_active_document_context(tab.display_path(), &source, tab.buffer().line_count());
        }
    }
    if let Ok(controller) = state.controller.try_borrow() {
        let entries = crate::workbench_app::quick_open::plugin_commands::PluginCommandEntry::from_snapshot(
            controller.plugin_snapshot(),
        );
        state.shell.w6.quick_open.set_plugin_commands(entries);
    }
    state.shell.w6.quick_open.open_with_mode(mode);
}

/// Syncs Quick Open generation/loading after switching the active workspace root.
pub(crate) fn sync_quick_open_after_workspace_switch(
    state: &mut WorkbenchState,
    workspace_gen: u64,
    workspace_title: &str,
) {
    let qo = &mut state.shell.w6.quick_open;
    qo.set_workspace_gen(workspace_gen);
    qo.loading = true;
    state.lsp_bridge.on_workspace_switched();
    state.shell.notice = Some(tr_args(
        "dialog-workspace-switched",
        &[("title", ArgValue::Str(workspace_title))],
    ));
}

/// Captures the current active file and scroll/caret location onto `nav_history` before a jump.
pub(crate) fn record_current_nav_origin(state: &mut WorkbenchState) {
    let origin = state.controller.try_borrow().ok().and_then(|c| {
        let vid = c.active_view_id()?;
        let path = c.display_path_for_view(vid)?;
        let vs = c.active_view_state();
        Some((std::path::PathBuf::from(path), vs.scroll_line as u32, vs.scroll_col as u32))
    });
    if let Some((path, line, col)) = origin {
        state.shell.w6.tabs_ui.nav_history.record(path, (line, col));
    }
}

/// Records the active editor's current file/line/col as the last-edit location (`Ctrl+Shift+Backspace`).
pub(crate) fn record_current_edit_location(state: &mut WorkbenchState) {
    let loc = state.controller.try_borrow().ok().and_then(|c| {
        let vid = c.active_view_id()?;
        let path = c.display_path_for_view(vid)?;
        let (line, col) = c.active_cursor_line_and_slice_byte()?;
        Some((std::path::PathBuf::from(path), line as u32, col as u32))
    });
    if let Some((path, line, col)) = loc {
        state.shell.w6.tabs_ui.nav_history.record_edit(path, (line, col));
    }
}

/// Applies one accepted Quick Open entry across Files, Go-to-Line, Commands, and Symbols.
#[allow(
    clippy::too_many_lines,
    reason = "Flat exhaustive dispatch across accepted Quick Open actions"
)]
pub(crate) fn apply_quick_open_accept(
    state: &mut WorkbenchState,
    accepted: QuickOpenAccept,
) -> Result<(), String> {
    if matches!(
        accepted,
        QuickOpenAccept::OpenFile { .. }
            | QuickOpenAccept::OpenFileAt { .. }
            | QuickOpenAccept::GoToLine { .. }
            | QuickOpenAccept::GoToSymbol { .. }
    ) {
        record_current_nav_origin(state);
    }
    match accepted {
        QuickOpenAccept::OpenFile { path } => {
            state.shell.w6.quick_open.mru.record_file(&path);
            state.shell.preview_active = false; state.shell.active_input = ActiveInput::Editor;
            let mut active_raw = None;
            let res = super::reduce::with_controller(state, |c| {
                c.open_file(&path)?; active_raw = c.active_view_id().map(kode_core::services::ViewId::raw); Ok(())
            });
            state.shell.w6.tabs_ui.reveal_active_tab(active_raw); crate::workbench_app::messages::explorer_click::auto_reveal_active_file(state); res
        }
        QuickOpenAccept::OpenFileAt { path, line, col } => {
            state.shell.w6.quick_open.mru.record_file(&path);
            state.shell.preview_active = false; state.shell.active_input = ActiveInput::Editor;
            let (mut next_scroll, mut active_raw) = (state.shell.editor_scroll_line, None);
            super::reduce::with_controller(state, |c| {
                c.open_file(&path)?; c.jump_to_line_col_centered(line.saturating_sub(1), col.saturating_sub(1));
                next_scroll = c.active_view_state().scroll_line; active_raw = c.active_view_id().map(kode_core::services::ViewId::raw); Ok(())
            })?;
            state.shell.w6.tabs_ui.reveal_active_tab(active_raw); crate::workbench_app::messages::explorer_click::auto_reveal_active_file(state); state.shell.editor_scroll_line = next_scroll; Ok(())
        }
        QuickOpenAccept::GoToLine { line, col } | QuickOpenAccept::GoToSymbol { line, col, .. } => {
            state.shell.active_input = ActiveInput::Editor;
            let mut next_scroll = state.shell.editor_scroll_line;
            super::reduce::with_controller(state, |c| {
                c.jump_to_line_col_centered(line.saturating_sub(1), col.saturating_sub(1));
                next_scroll = c.active_view_state().scroll_line;
                Ok(())
            })?;
            state.shell.editor_scroll_line = next_scroll;
            Ok(())
        }
        QuickOpenAccept::RunPluginCommand {
            plugin_id,
            command_id,
            title,
        } => {
            state.shell.w6.quick_open.mru.record_command(&command_id);
            state.shell.notice = Some(format!("[{plugin_id}] {title}"));
            Ok(())
        }
        QuickOpenAccept::RunCommand { id, action } => {
            state.shell.w6.quick_open.mru.record_command(id);
            match action {
            QuickOpenAction::SwitchMode(next_mode) => { open_quick_open(state, next_mode); Ok(()) }
            QuickOpenAction::OpenFindInFile => {
                let mut find = state.shell.w6.find_replace.clone();
                find.open_find(); find.sync_to_w6(state);
                state.shell.w6.find_replace = find; state.shell.active_input = ActiveInput::EditorFind;
                Ok(())
            }
            QuickOpenAction::OpenReplaceInFile => {
                let mut find = state.shell.w6.find_replace.clone();
                find.open_replace(); find.sync_to_w6(state);
                state.shell.w6.find_replace = find; state.shell.active_input = ActiveInput::EditorFind;
                Ok(())
            }
            QuickOpenAction::SetThemeDark => { state.shell.theme = crate::workbench_app::theme::UiTheme::Dark; Ok(()) }
            QuickOpenAction::SetThemeLight => { state.shell.theme = crate::workbench_app::theme::UiTheme::Light; Ok(()) }
            QuickOpenAction::Undo => super::reduce::with_controller(state, |c| { let _ = c.undo_active()?; Ok(()) }),
            QuickOpenAction::Redo => super::reduce::with_controller(state, |c| { let _ = c.redo_active()?; Ok(()) }),
            QuickOpenAction::CloseActiveTab => { let vid = state.controller.try_borrow().ok().and_then(|c| c.active_view_id()); if let Some(vid) = vid { crate::workbench_app::tabs_state::reopen::close_view_and_record(state, vid, None)?; } Ok(()) }
            QuickOpenAction::ReopenClosedTab => { let _ = crate::workbench_app::tabs_state::reopen::reopen_closed_tab(state); Ok(()) }
            QuickOpenAction::ToggleRightDock => {
                state.shell.right.open = !state.shell.right.open;
                state.shell.reconcile_active_input();
                Ok(())
            }
            QuickOpenAction::TogglePerfHud => {
                let _ = state.shell.w6.telemetry.toggle_hud();
                Ok(())
            }
            QuickOpenAction::GoToDefinition => {
                let _ = crate::workbench_app::input::diff_lsp_events::handle_go_to_definition(state);
                Ok(())
            }
            QuickOpenAction::Command(cmd) => {
                let msg = super::Command::decode(cmd.raw());
                if msg != WorkbenchMsg::Noop
                    && let Ok(Some(rem)) = super::reduce_p1::try_reduce_p1(state, msg)
                {
                    super::reduce_tools::reduce_tool_message(state, rem)?;
                }
                Ok(())
            }
            edit_action => super::palette_edit_ops::apply_edit_palette_action(state, edit_action),
            }
        }
    }
}

/// Opens the Tab Context Menu for either a regular editor tab or the active Diff tab.
fn open_tab_context_menu(state: &mut WorkbenchState, view_id: kode_core::services::ViewId) {
    use crate::workbench_app::emit::editor::tab_menu::DIFF_TAB_MENU_VIEW_RAW;
    state.shell.close_popup();
    state.shell.overflow_zone = None;
    state.shell.w6.explorer_menu_anchor = None;
    state.shell.w6.explorer_menu_target = None;
    // Clear any drag state set by the secondary press before opening the menu.
    state.shell.w6.tabs_ui.dragging_view = None;
    let anchor = state.shell.w6.last_pointer_pos.map_or((240.0, 80.0), |p| (p.x.0, p.y.0));
    if view_id.raw() == DIFF_TAB_MENU_VIEW_RAW {
        let path = state.controller.try_borrow().ok().and_then(|c| c.git_log().active_diff_target().map(|(p, _)| p)).unwrap_or_default();
        state.shell.w6.tab_menu.open_diff_at(path, Some(anchor));
        return;
    }
    let (path, group) = state.controller.try_borrow().ok().map(|c| {
        let path = c.display_path_for_view(view_id).unwrap_or_default();
        let group = c.split_layout().group_for_view(view_id).unwrap_or(crate::workbench_app::controller::split_groups::EditorGroupId::Primary);
        (path, group)
    }).unwrap_or((String::new(), crate::workbench_app::controller::split_groups::EditorGroupId::Primary));
    state.shell.w6.tab_menu.open_at(view_id, group, path, Some(anchor));
}

/// Dispatches one clicked item from the Tab right-click context menu.
#[allow(
    clippy::too_many_lines,
    reason = "Flat exhaustive dispatch across all 14 tab context menu actions"
)]
pub(crate) fn reduce_tab_context_action(
    state: &mut WorkbenchState,
    action: TabContextMenuAction,
) -> Result<(), String> {
    let menu = state.shell.w6.tab_menu.clone();
    state.shell.w6.tab_menu.close();
    let Some(target_view) = menu.target_view else {
        return Ok(());
    };
    let group = menu.target_group;
    let _ = super::reduce::with_controller(state, |c| { c.sync_split_layout(); Ok(()) });
    if menu.is_diff && matches!(action, TabContextMenuAction::Close | TabContextMenuAction::CloseOthers | TabContextMenuAction::CloseAll | TabContextMenuAction::OpenInSecondarySplit | TabContextMenuAction::SplitDown) {
        return super::reduce::with_controller(state, |c| {
            if matches!(action, TabContextMenuAction::Close | TabContextMenuAction::CloseAll) { c.git_log_mut().close_diff(); c.sync_diff_active(); }
            if matches!(action, TabContextMenuAction::CloseOthers | TabContextMenuAction::CloseAll) {
                for vid in c.split_layout().all_tabs(group) { let _ = c.close_view_in_split_group(group, vid); }
            }
            if action == TabContextMenuAction::OpenInSecondarySplit { c.split_right()?; } else if action == TabContextMenuAction::SplitDown { c.split_down()?; }
            Ok(())
        });
    }
    match action {
        TabContextMenuAction::Close => crate::workbench_app::tabs_state::reopen::close_view_and_record(state, target_view, Some(group)),
        TabContextMenuAction::CloseOthers => { let v: Vec<_> = state.controller.try_borrow().ok().map(|c| c.split_layout().tabs_other_than(group, target_view)).unwrap_or_default().into_iter().filter(|id| !state.shell.w6.tabs_ui.is_pinned(id.raw())).collect(); close_relative_tabs(state, group, target_view, &v); Ok(()) }
        TabContextMenuAction::CloseToRight => { let v = relative_unpinned_tabs(state, group, target_view, true); close_relative_tabs(state, group, target_view, &v); Ok(()) }
        TabContextMenuAction::CloseSaved => { let views: Vec<_> = state.controller.try_borrow().ok().map(|c| c.split_layout().saved_tabs(group, |vid| c.is_view_dirty(vid))).unwrap_or_default().into_iter().filter(|id| !state.shell.w6.tabs_ui.is_pinned(id.raw())).collect(); crate::workbench_app::tabs_state::reopen::close_views_and_record(state, group, &views); Ok(()) }
        TabContextMenuAction::CloseAll => { let views = state.controller.try_borrow().ok().map(|c| c.split_layout().all_tabs(group)).unwrap_or_default(); crate::workbench_app::tabs_state::reopen::close_views_and_record(state, group, &views); Ok(()) }
        TabContextMenuAction::CopyPath => {
            if !menu.target_path.is_empty() {
                let root = state.controller.try_borrow().ok().map(|c| c.workspace_root_str()).unwrap_or_default();
                let text = crate::workbench_app::controller::explorer_ops::resolve_display_abs_path(std::path::Path::new(&root), &menu.target_path);
                state.pending_commands.push(PlatformCommand::SetClipboardText { text });
            }
            Ok(())
        }
        TabContextMenuAction::RevealInExplorer => {
            if !menu.target_path.is_empty() && state.window_id.is_defined() {
                let root = state.controller.try_borrow().ok().map(|c| c.workspace_root_str()).unwrap_or_default();
                let path = crate::workbench_app::controller::explorer_ops::resolve_display_abs_path(std::path::Path::new(&root), &menu.target_path);
                state.pending_commands.push(PlatformCommand::RevealInFileManager { window: state.window_id, path });
            }
            Ok(())
        }
        TabContextMenuAction::OpenInSecondarySplit => super::reduce::with_controller(state, |c| {
            let _ = c.activate_view(target_view);
            c.split_right()
        }),
        TabContextMenuAction::CloseToLeft => { let views = relative_unpinned_tabs(state, group, target_view, false); crate::workbench_app::tabs_state::reopen::close_views_and_record(state, group, &views); Ok(()) }
        TabContextMenuAction::TogglePin => {
            let live = state.controller.try_borrow().map(|c| c.live_tab_view_ids()).unwrap_or_default();
            let _ = state.shell.w6.tabs_ui.toggle_pin_in_order(target_view.raw(), &live);
            Ok(())
        }
        TabContextMenuAction::Rename => {
            if !menu.target_path.is_empty() {
                let name = menu
                    .target_path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&menu.target_path);
                state.shell.w6.tabs_ui.rename = Some(
                    crate::workbench_app::tabs_state::TabRenameState::begin(
                        target_view.raw(),
                        name,
                    ),
                );
            }
            Ok(())
        }
        TabContextMenuAction::SplitDown => super::reduce::with_controller(state, |c| {
            let _ = c.activate_view(target_view);
            c.split_down()
        }),
        TabContextMenuAction::MoveToNewWindow => {
            state.shell.notice = Some(tr("dialog-move-tab-new-window"));
            Ok(())
        }
        TabContextMenuAction::CopyRelativePath => {
            if !menu.target_path.is_empty() {
                let root = state.controller.try_borrow().ok().map(|c| c.workspace_root_str()).unwrap_or_default();
                let text = crate::workbench_app::controller::explorer_ops::resolve_display_rel_path(std::path::Path::new(&root), &menu.target_path);
                state.pending_commands.push(PlatformCommand::SetClipboardText { text });
            }
            Ok(())
        }
    }
}

/// Collects unpinned tabs strictly to the right (or left) of `target` in visual left-grouped order.
fn relative_unpinned_tabs(state: &WorkbenchState, group: crate::workbench_app::controller::split_groups::EditorGroupId, target: kode_core::services::ViewId, right: bool) -> Vec<kode_core::services::ViewId> {
    let raw_ids: Vec<u64> = state.controller.try_borrow().ok().map(|c| c.split_layout().all_tabs(group).into_iter().map(kode_core::services::ViewId::raw).collect()).unwrap_or_default();
    let ordered = state.shell.w6.tabs_ui.visual_tab_order(&raw_ids);
    let Some(idx) = ordered.iter().position(|&id| id == target.raw()) else { return Vec::new(); };
    let slice = if right { &ordered[idx + 1..] } else { &ordered[..idx] };
    slice.iter().copied().filter(|&id| !state.shell.w6.tabs_ui.is_pinned(id)).map(kode_core::services::ViewId::new).collect()
}

/// Closes `views` and focuses `target_view` only if the previously active tab actually closed.
fn close_relative_tabs(state: &mut WorkbenchState, group: crate::workbench_app::controller::split_groups::EditorGroupId, target: kode_core::services::ViewId, views: &[kode_core::services::ViewId]) {
    let prev = state.controller.try_borrow().ok().and_then(|c| c.active_view_id());
    crate::workbench_app::tabs_state::reopen::close_views_and_record(state, group, views);
    let lost_active = prev.is_some_and(|p| state.controller.try_borrow().is_ok_and(|c| !c.registry_view_ids().contains(&p)));
    if lost_active { let _ = super::reduce::with_controller(state, |c| c.activate_view(target)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::workbench_app::controller::KodeWorkbench;
    use kpui::types::WindowId;

    #[test]
    fn open_quick_open_uses_bounded_window_on_large_documents() {
        let dir = std::env::temp_dir().join(format!(
            "kode-d5-quick-open-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let mut content = String::from("pub fn early_symbol() {}\n");
        content.push_str(&"// padding line for bounded quick open test\n".repeat(7000));
        assert!(content.len() > kode_buffer::MAX_BOUNDED_WINDOW_BYTES);
        content.push_str("pub fn beyond_window_symbol() {}\n");
        std::fs::write(dir.join("big.rs"), &content).unwrap_or_else(|e| panic!("{e}"));

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        wb.open_file("big.rs").unwrap_or_else(|e| panic!("{e}"));
        let controller = Rc::new(RefCell::new(wb));
        let mut state = WorkbenchState::new(controller, WindowId::INVALID);

        open_quick_open(&mut state, QuickOpenMode::Symbols);
        let names: Vec<&str> = state
            .shell
            .w6
            .quick_open
            .active_symbols
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert!(names.contains(&"early_symbol"));
        assert!(!names.contains(&"beyond_window_symbol"));
        assert!(state.shell.w6.quick_open.active_line_count > 7000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
