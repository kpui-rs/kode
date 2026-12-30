// @author kongweiguang

//! Tool-panel, popup, focus, and inline new-entry prompt reducer helpers.

#[path = "reduce_tools/format_save.rs"]
pub(crate) mod format_save;

use super::reduce::{controller_mut, with_controller};
use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, CommitGroup, NewEntryPrompt, PanelId};

/// Applies independent tool subtabs, popups, naming prompts, and explicit Wave 5 stubs.
pub(super) fn reduce_tool_message(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::NewFile => open_new_entry_prompt(state, false),
        WorkbenchMsg::NewFolder => open_new_entry_prompt(state, true),
        WorkbenchMsg::SaveActive => format_save::save_active_with_optional_format(state),
        WorkbenchMsg::TogglePopup(popup) => super::menu_bar::toggle_popup(state, popup),
        WorkbenchMsg::TabOverflowPrev => {
            if state.shell.open_popup
                == Some(crate::workbench_app::shell_state::PopupKind::TabOverflow)
            {
                state.shell.tab_overflow_page = state.shell.tab_overflow_page.saturating_sub(1);
            }
            Ok(())
        }
        WorkbenchMsg::TabOverflowNext => {
            if state.shell.open_popup
                == Some(crate::workbench_app::shell_state::PopupKind::TabOverflow)
            {
                state.shell.tab_overflow_page = state.shell.tab_overflow_page.saturating_add(1);
            }
            Ok(())
        }
        WorkbenchMsg::CloseOverlays => {
            state.shell.menu_bar.close();
            state.shell.diff_options_open = false;
            state.shell.close_popup();
            state.shell.overflow_zone = None;
            super::settings_h3::settings_draft::close_if_open(state);
            state.shell.new_entry_prompt = None;
            with_controller(state, |controller| {
                controller.cancel_pending_close();
                Ok(())
            })
        }
        WorkbenchMsg::ToggleIgnoredFiles => {
            state.shell.close_popup();
            let showing = {
                let mut controller = controller_mut(state)?;
                controller.toggle_ignored_files()?
            };
            state.shell.show_ignored_files = showing;
            Ok(())
        }
        WorkbenchMsg::FocusEditor => {
            state.shell.active_input = ActiveInput::Editor;
            Ok(())
        }
        WorkbenchMsg::FocusSearch => {
            state.shell.w6.find_in_files_open = false;
            state.shell.activate_panel(PanelId::Search);
            state.shell.active_input = ActiveInput::Search;
            Ok(())
        }
        WorkbenchMsg::FocusCommit => {
            state.shell.activate_panel(PanelId::Commit);
            state.shell.active_input = ActiveInput::Commit;
            Ok(())
        }
        WorkbenchMsg::FocusTerminal => {
            state.shell.activate_panel(PanelId::Terminal);
            let command = state.shell.settings.terminal_shell.command();
            crate::workbench_app::sync_terminal_geometry_for_state(state);
            let _ = with_controller(state, |c| c.ensure_default_terminal(command));
            state.shell.active_input = ActiveInput::Terminal;
            Ok(())
        }
        other => reduce_tool_view_message(state, other),
    }
}

/// Handles tab-rail horizontal overflow scrolling and live pointer drag-to-reorder.
pub(super) fn handle_tab_rail_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    use crate::workbench_app::emit::editor::tabs::{
        TAB_RAIL_DRAG_BEGIN_TAG, TAB_RAIL_DRAG_END, TAB_RAIL_DRAG_OVER_TAG, TAB_RAIL_SCROLL_LEFT,
        TAB_RAIL_SCROLL_RIGHT, TAB_RAIL_TOGGLE_PIN_TAG,
    };
    let tag = raw & 0xff;
    let view_raw = raw >> 8;
    let live: Vec<u64> = state
        .controller
        .try_borrow()
        .map(|c| c.live_tab_view_ids())
        .unwrap_or_default();
    let tab_ui = &mut state.shell.w6.tabs_ui;
    match tag {
        TAB_RAIL_SCROLL_LEFT => tab_ui.scroll_tabs_by(-1, live.len()),
        TAB_RAIL_SCROLL_RIGHT => tab_ui.scroll_tabs_by(1, live.len()),
        TAB_RAIL_DRAG_BEGIN_TAG => tab_ui.dragging_view = Some(view_raw),
        TAB_RAIL_DRAG_OVER_TAG => {
            if let Some(from) = tab_ui.dragging_view {
                tab_ui.reorder_tab(from, view_raw, &live);
            }
        }
        TAB_RAIL_DRAG_END => tab_ui.dragging_view = None,
        TAB_RAIL_TOGGLE_PIN_TAG => {
            let _ = tab_ui.toggle_pin_in_order(view_raw, &live);
        }
        _ => {}
    }
    Ok(())
}

/// Dispatches an editor right-click context menu action and restores Editor focus.
pub(super) fn handle_editor_context_action(
    state: &mut WorkbenchState,
    raw: u64,
) -> Result<(), String> {
    use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
    state.shell.w6.editor_context_menu = None;
    state.shell.active_input = ActiveInput::Editor;
    let action = EditorContextAction::decode(raw);
    match action {
        EditorContextAction::Dismiss => {}
        EditorContextAction::Cut => {
            let _ = crate::workbench_app::input::handle_platform_event(
                state,
                &kpui::platform::PlatformEvent::KeyInput {
                    window: state.window_id,
                    virtual_key: 0x58,
                    pressed: true,
                    modifiers: 2,
                },
            );
        }
        EditorContextAction::Copy => {
            let _ = crate::workbench_app::input::handle_platform_event(
                state,
                &kpui::platform::PlatformEvent::KeyInput {
                    window: state.window_id,
                    virtual_key: 0x43,
                    pressed: true,
                    modifiers: 2,
                },
            );
        }
        EditorContextAction::Paste => {
            let _ = crate::workbench_app::input::handle_platform_event(
                state,
                &kpui::platform::PlatformEvent::KeyInput {
                    window: state.window_id,
                    virtual_key: 0x56,
                    pressed: true,
                    modifiers: 2,
                },
            );
        }
        EditorContextAction::SelectAll => {
            let _ = crate::workbench_app::input::handle_platform_event(
                state,
                &kpui::platform::PlatformEvent::KeyInput {
                    window: state.window_id,
                    virtual_key: 0x41,
                    pressed: true,
                    modifiers: 2,
                },
            );
        }
        EditorContextAction::GoToDefinition => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_go_to_definition(state);
        }
        EditorContextAction::GoToTypeDefinition => {
            let _ =
                crate::workbench_app::input::diff_lsp_events::handle_go_to_type_definition(state);
        }
        EditorContextAction::FormatDocument => {
            let _ = format_save::format_selection_or_document(state);
        }
        EditorContextAction::ShowFileHistory => super::palette_edit_ops::show_active_file_history(state),
        EditorContextAction::CompareWithBranch => crate::workbench_app::emit::overlays::compare_branch::open_for_active_file(state),
        EditorContextAction::CompareBranchDismiss => crate::workbench_app::emit::overlays::compare_branch::dismiss(state),
        EditorContextAction::CompareBranchSelect(idx) => crate::workbench_app::emit::overlays::compare_branch::select_branch_index(state, idx),
        EditorContextAction::PluginItem(idx) => {
            if let Ok(c) = state.controller.try_borrow()
                && let Some(item) = c.plugin_snapshot().contributions.context_menu_items.get(idx)
            {
                state.shell.notice = Some(format!("[{}] {}", item.plugin_id, item.title));
            }
        }
    }
    // Menu clicks originate from pointer actions, not Ctrl chords, so never swallow the next key.
    state.shell.suppress_ctrl_char = None;
    state.shell.active_input = ActiveInput::Editor;
    Ok(())
}

/// Opens the Git Log filter bar and triggers deferred initial history loading.
fn focus_git_log_filter(state: &mut WorkbenchState) {
    state.shell.git_console = false;
    state.shell.git_filter_bar_open = true;
    state.shell.activate_panel(PanelId::Git);
    let _ = with_controller(state, |c| {
        c.ensure_git_log_loaded();
        Ok(())
    });
    state.shell.active_input = ActiveInput::GitLogFilter;
}

/// Opens the inline New File / New Folder naming prompt before any filesystem mutation.
fn open_new_entry_prompt(state: &mut WorkbenchState, is_dir: bool) -> Result<(), String> {
    state.shell.close_popup();
    state.shell.overflow_zone = None;
    let base_dir = controller_mut(state)?.active_entry_base_dir();
    state.shell.new_entry_prompt = Some(NewEntryPrompt {
        is_dir,
        base_dir,
        input: String::new(),
        error: None,
    });
    Ok(())
}

/// Confirms or cancels the active inline New File / New Folder prompt.
pub(super) fn reduce_new_entry(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::CancelNewEntry => {
            state.shell.new_entry_prompt = None;
            Ok(())
        }
        WorkbenchMsg::ConfirmNewEntry => {
            let Some(prompt) = state.shell.new_entry_prompt.clone() else {
                return Ok(());
            };
            let outcome = controller_mut(state).and_then(|mut controller| {
                controller.create_entry(&prompt.base_dir, &prompt.input, prompt.is_dir)
            });
            match outcome {
                Ok(_) => {
                    state.shell.new_entry_prompt = None;
                    state.shell.active_input = ActiveInput::Editor;
                    Ok(())
                }
                Err(error) => {
                    if let Some(active) = state.shell.new_entry_prompt.as_mut() {
                        active.error = Some(error);
                    }
                    Ok(())
                }
            }
        }
        _ => Ok(()),
    }
}

/// Resolves an additive path identity before entering the controller boundary.
fn interned_path(state: &WorkbenchState, id: u64) -> Result<String, String> {
    state
        .paths
        .try_borrow()
        .map_err(|_| "path interner is already borrowed".to_string())?
        .get(id)
        .map(str::to_string)
        .ok_or_else(|| "the requested path is no longer available".to_string())
}

/// Opens a file by interned path ID, auto-routing image/SVG/CSV/binary files to Preview.
pub(super) fn open_file(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    let path = interned_path(state, id)?;
    let (auto_preview, has_preview) = {
        let mut controller = controller_mut(state)?;
        if controller.is_diff_toolbar_active() {
            controller.git_log_mut().close_diff();
            controller.sync_diff_active();
        }
        let auto = if controller.should_open_async(&path) {
            // Large/slow files create a loading tab first and finish reading off the UI thread.
            controller.open_file_async(&path)?;
            None
        } else {
            controller.open_file_routed(&path)?
        };
        (auto, controller.has_preview_snapshot())
    };
    if auto_preview.is_some() {
        state.shell.preview_active = true;
    } else if has_preview {
        // Markdown auto-opened live preview for side-by-side Split mode without hiding source.
        state.shell.preview_active = false;
    }
    state.shell.w6.quick_open.mru.record_file(&path);
    Ok(())
}

/// Opens a file at a 1-based `(line, col)` target, clearing any active Diff overlay first.
pub(super) fn open_location(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    let target = state
        .paths
        .try_borrow()
        .map_err(|_| "path interner is already borrowed".to_string())?
        .get_location(id)
        .cloned()
        .ok_or_else(|| "the requested location is no longer available".to_string())?;
    let res = with_controller(state, |controller| {
        if controller.is_diff_toolbar_active() {
            controller.git_log_mut().close_diff();
            controller.sync_diff_active();
        }
        controller.open_file_at(&target.path, target.line, target.col)?;
        controller.center_active_cursor_in_viewport();
        controller.select_search_hit_span_if_present(&target.path, target.line, target.col);
        Ok(())
    });
    if res.is_ok() { state.shell.w6.quick_open.mru.record_file(&target.path); }
    res
}

/// Toggles an Explorer directory by interned path ID.
pub(super) fn toggle_directory(state: &WorkbenchState, id: u64) -> Result<(), String> {
    let path = interned_path(state, id)?;
    with_controller(state, |controller| {
        controller.toggle_directory(&path).map(|_| ())
    })
}

/// Applies dock toggles, idempotent Open actions, Commit grouping, and tool subtabs.
#[allow(
    clippy::too_many_lines,
    reason = "Flat exhaustive dispatch across tool-panel and popup messages."
)]
fn reduce_tool_view_message(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::ToggleLeftDock => {
            state.shell.close_popup();
            state.shell.left.open = !state.shell.left.open;
        }
        WorkbenchMsg::ToggleBottomDock => {
            state.shell.close_popup();
            if state.shell.bottom.open && state.shell.bottom.active == PanelId::Terminal {
                let _ = with_controller(state, |controller| {
                    controller.detach_terminal_view();
                    Ok(())
                });
            }
            state.shell.bottom.open = !state.shell.bottom.open;
            if state.shell.bottom.open && state.shell.bottom.active == PanelId::Terminal {
                let command = state.shell.settings.terminal_shell.command();
                crate::workbench_app::sync_terminal_geometry_for_state(state);
                let _ = with_controller(state, |c| c.ensure_default_terminal(command));
                state.shell.active_input = ActiveInput::Terminal;
            } else if state.shell.bottom.open && state.shell.bottom.active == PanelId::Git {
                let _ = with_controller(state, |c| {
                    c.ensure_git_log_loaded();
                    Ok(())
                });
            }
        }
        WorkbenchMsg::FocusGitLogFilter => focus_git_log_filter(state),
        WorkbenchMsg::OpenGitLog => {
            state.shell.close_popup();
            state.shell.git_console = false;
            state.shell.activate_panel(PanelId::Git);
            let _ = with_controller(state, |c| {
                c.ensure_git_log_loaded();
                Ok(())
            });
        }
        WorkbenchMsg::OpenCommit => {
            state.shell.close_popup();
            state.shell.activate_panel(PanelId::Commit);
            state.shell.active_input = ActiveInput::Commit;
            let _ = with_controller(state, |c| {
                c.ensure_commit_metadata_loaded();
                Ok(())
            });
        }
        WorkbenchMsg::CommitStub => {
            state.shell.notice = Some("Commit actions are reserved for WP-G2".to_string());
        }
        WorkbenchMsg::GroupByStatus => state.shell.commit_group = CommitGroup::Status,
        WorkbenchMsg::GroupByDir => state.shell.commit_group = CommitGroup::Directory,
        WorkbenchMsg::GroupByFlat => state.shell.commit_group = CommitGroup::Flat,
        WorkbenchMsg::GitLog => {
            state.shell.git_console = false;
            let _ = with_controller(state, |c| {
                c.git_log_mut().ensure_loaded_or_refresh_async();
                Ok(())
            });
        }
        WorkbenchMsg::GitConsole => state.shell.git_console = true,
        WorkbenchMsg::ProblemsCurrent => {
            state.shell.problems_project = false;
            state.shell.w6.problems_panel.scope = crate::workbench_app::emit::bottom::problems::ProblemsScope::CurrentFile;
        }
        WorkbenchMsg::ProblemsProject => {
            state.shell.problems_project = true;
            state.shell.w6.problems_panel.scope = crate::workbench_app::emit::bottom::problems::ProblemsScope::Workspace;
        }
        WorkbenchMsg::ResolveMergeConflict(packed) => return crate::workbench_app::controller::git_commit::conflict::reduce_resolve_merge_conflict(state, packed),
        WorkbenchMsg::FindToggleCase | WorkbenchMsg::FindToggleWholeWord | WorkbenchMsg::FindToggleRegex
        | WorkbenchMsg::FindToggleInSelection | WorkbenchMsg::FindFocusQuery | WorkbenchMsg::FindPrev
        | WorkbenchMsg::FindNext | WorkbenchMsg::FindReplaceOne | WorkbenchMsg::FindReplaceAll | WorkbenchMsg::FindClose => reduce_find_replace(state, message),
        other @ (WorkbenchMsg::G3(_)
        | WorkbenchMsg::DiffToggleFold(_)
        | WorkbenchMsg::DiffJumpToHunk(_)
        | WorkbenchMsg::DiffRevertHunk(_)
        | WorkbenchMsg::DiffStageHunk(_)
        | WorkbenchMsg::GitLogSelectCommit(_)
        | WorkbenchMsg::GitLogSelectBranch(_)
        | WorkbenchMsg::GitLogSelectParent(_)
        | WorkbenchMsg::GitLogOpenCommitFile(_)
        | WorkbenchMsg::GitLogToggleDir(_)) => return super::g3::reduce_g3(state, other),
        other => {
            return crate::workbench_app::controller::git_commit::reduce_git_commit_message(
                state, other,
            );
        }
    }
    Ok(())
}

/// Applies inline Find & Replace bar button commands against `Wave6ShellState::find_replace`.
pub(crate) fn reduce_find_replace(state: &mut WorkbenchState, message: WorkbenchMsg) {
    use kode_buffer::SearchDirection;
    let mut find = std::mem::take(&mut state.shell.w6.find_replace);
    match message {
        WorkbenchMsg::FindToggleCase => {
            find.toggle_case_sensitive();
            let _ = crate::workbench_app::input::run_find_with_state(
                state,
                &mut find,
                SearchDirection::Forward,
            );
        }
        WorkbenchMsg::FindToggleWholeWord => {
            find.toggle_whole_word();
            let _ = crate::workbench_app::input::run_find_with_state(
                state,
                &mut find,
                SearchDirection::Forward,
            );
        }
        WorkbenchMsg::FindToggleRegex => {
            find.toggle_regex();
            let _ = crate::workbench_app::input::run_find_with_state(
                state,
                &mut find,
                SearchDirection::Forward,
            );
        }
        WorkbenchMsg::FindToggleInSelection => {
            let sel = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_view_state().selection_range());
            find.toggle_in_selection(sel);
            let _ = crate::workbench_app::input::run_find_with_state(
                state,
                &mut find,
                SearchDirection::Forward,
            );
        }
        WorkbenchMsg::FindFocusQuery => {
            find.open = true;
            find.focus_replace = false;
            state.shell.active_input = ActiveInput::EditorFind;
        }
        WorkbenchMsg::FindPrev => {
            let _ = crate::workbench_app::input::run_find_with_state(state, &mut find, SearchDirection::Backward);
        }
        WorkbenchMsg::FindNext => {
            let _ = crate::workbench_app::input::run_find_with_state(state, &mut find, SearchDirection::Forward);
        }
        WorkbenchMsg::FindReplaceOne => {
            let _ = crate::workbench_app::input::replace_current_with_state(state, &mut find);
        }
        WorkbenchMsg::FindReplaceAll => {
            let _ = crate::workbench_app::input::replace_all_with_state(state, &mut find);
        }
        WorkbenchMsg::FindClose => {
            find.close();
            state.shell.active_input = ActiveInput::Editor;
        }
        _ => {}
    }
    find.sync_to_w6(state);
    state.shell.w6.find_replace = find;
}
