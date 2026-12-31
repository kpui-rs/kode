// @author kongweiguang

//! Synchronous workbench reduction over shell state and existing product domains.

use std::cell::RefMut;

use kpui::platform::PlatformCommand;
use kpui::prelude::{CloseDecision, Effect, ReduceError, Tx, ValueState, WindowId};

use super::reduce_editor_settings::{hydrate_startup_settings, try_reduce_p1};
use super::reduce_tools::{reduce_new_entry, reduce_tool_message};
use super::{WindowAction, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::shell_state::{ActiveInput, DockArea, PanelId};

/// Applies one typed action and preserves active notices until dismissed or superseded.
#[allow(clippy::too_many_lines, reason = "Top-level workbench message dispatch")]
pub(crate) fn reduce_workbench(
    state: &mut ValueState<WorkbenchState>,
    message: WorkbenchMsg,
    transaction: &mut Tx,
) -> Result<(), ReduceError> {
    hydrate_startup_settings(&mut state.0);
    let _ = crate::workbench_app::input::explorer_view::reconcile(&mut state.0);
    let impact_before = super::impact::ImpactSnapshot::capture(&state.0);
    super::menu_bar::sync_for_message(&mut state.0, &message);
    let persist = crate::workbench_app::controller::msg_affects_session(&message);
    let session_before = crate::workbench_app::controller::SessionPersistKey::capture(&state.0);
    super::explorer_click::blur_for_message(&mut state.0, &message);
    let geom_before = crate::workbench_app::region_frame::capture_geometry_key_for_state(&state.0);
    let impact_msg = message.clone();
    let result = match message {
        message @ (WorkbenchMsg::ToggleLeftPanel(_)
        | WorkbenchMsg::ToggleRightPanel(_)
        | WorkbenchMsg::ToggleBottomPanel(_)
        | WorkbenchMsg::HidePanel(_)
        | WorkbenchMsg::RestorePanel(_)
        | WorkbenchMsg::MovePanel(_, _)
        | WorkbenchMsg::ToggleOverflow(_)) => reduce_panel_message(&mut state.0, message),
        message @ (WorkbenchMsg::OpenFile(_)
        | WorkbenchMsg::OpenLocation(_)
        | WorkbenchMsg::ToggleDir(_)
        | WorkbenchMsg::ActivateTab(_)
        | WorkbenchMsg::CloseTab(_)
        | WorkbenchMsg::CollapseAllDirs
        | WorkbenchMsg::RefreshExplorer
        | WorkbenchMsg::LocateActiveFile
        | WorkbenchMsg::NewTab
        | WorkbenchMsg::SplitEditor | WorkbenchMsg::SplitRight | WorkbenchMsg::SplitDown
        | WorkbenchMsg::CloseSplit | WorkbenchMsg::MoveTabToOtherPane
        | WorkbenchMsg::FocusNextPane | WorkbenchMsg::FocusPrevPane
        | WorkbenchMsg::TogglePreview) => {
            let is_open = matches!(message, WorkbenchMsg::OpenFile(_) | WorkbenchMsg::OpenLocation(_));
            if is_open { super::search_quick_open::record_current_nav_origin(&mut state.0); }
            let res = reduce_document_message(&mut state.0, message);
            if is_open && res.is_ok() { super::search_quick_open::record_post_nav_location(&mut state.0); } res
        }
        message @ (WorkbenchMsg::ToggleSettings
        | WorkbenchMsg::SetSettingsCategory(_)
        | WorkbenchMsg::SetTheme(_)
        | WorkbenchMsg::ReturnToEditor) => reduce_settings_message(&mut state.0, message),
        WorkbenchMsg::CloseVetoCancel => with_controller(&state.0, |controller| {
            controller.cancel_pending_close();
            Ok(())
        }),
        WorkbenchMsg::CloseVetoApprove => approve_close(&state.0, transaction),
        WorkbenchMsg::JumpToLine(line) => {
            super::search_quick_open::record_current_nav_origin(&mut state.0);
            let r = with_controller(&state.0, |c| { c.jump_to_line_col_centered(line.saturating_sub(1), 0); Ok(()) });
            if r.is_ok() { super::search_quick_open::record_post_nav_location(&mut state.0); } r
        }
        WorkbenchMsg::TabRailAction(raw) => super::reduce_tools::handle_tab_rail_action(&mut state.0, raw),
        WorkbenchMsg::EditorContextAction(raw) => super::reduce_tools::handle_editor_context_action(&mut state.0, raw),
        WorkbenchMsg::WelcomeAction(raw) => crate::workbench_app::startup_view::reduce_welcome_action(&mut state.0, raw),
        WorkbenchMsg::PreviewAction(raw) => super::preview_actions::handle_preview_action(&mut state.0, raw),
        WorkbenchMsg::TopMenuAction(raw) => super::menu_bar::reduce_menu_bar_action(&mut state.0, raw),
        WorkbenchMsg::SaveAndApproveClose => save_and_approve_close(&state.0, transaction),
        WorkbenchMsg::DiscardAndApproveClose => discard_and_approve_close(&state.0, transaction),
        WorkbenchMsg::WindowAction(action) => window_action(&mut state.0, action, transaction),
        message @ (WorkbenchMsg::NewTerminal | WorkbenchMsg::CloseTerminal | WorkbenchMsg::SwitchTerminalSession(_)) => {
            reduce_terminal_session_message(&mut state.0, message)
        }
        message @ (WorkbenchMsg::ToggleSearchCase | WorkbenchMsg::ToggleSearchWholeWord | WorkbenchMsg::ToggleSearchRegex | WorkbenchMsg::RunSearch) => {
            reduce_search_message(&mut state.0, message)
        }
        message @ (WorkbenchMsg::ConfirmNewEntry | WorkbenchMsg::CancelNewEntry) => reduce_new_entry(&mut state.0, message),
        WorkbenchMsg::DismissNotice => {
            if state.0.shell.notice.take().is_none() {
                let _ = with_controller(&state.0, |c| { c.acknowledge_service_error(); Ok(()) });
            }
            Ok(())
        }
        WorkbenchMsg::Noop => Ok(()),
        other => match super::git_log_lsp::try_reduce_w9(&mut state.0, other) {
            Ok(None) => Ok(()),
            Err(error) => Err(error),
            Ok(Some(next)) => match super::search_quick_open::try_reduce_w8(&mut state.0, next) {
                Ok(None) => Ok(()),
                Err(error) => Err(error),
                Ok(Some(rest)) => match try_reduce_p1(&mut state.0, rest) {
                    Ok(Some(tail)) => reduce_tool_message(&mut state.0, tail),
                    Ok(None) => Ok(()),
                    Err(error) => Err(error),
                },
            },
        },
    };
    if let Err(error) = result { state.0.shell.notice = Some(error); } else { crate::workbench_app::controller::persist_if_session_changed(&state.0, persist, session_before); }
    super::git_log_lsp::sync_lsp_active_doc(&mut state.0);
    state.0.shell.notifications.bridge_legacy_notice(state.0.shell.notice.as_deref(), super::feedback::current_epoch_ms());
    crate::workbench_app::region_frame::sync_geometry_if_changed_for_state(&state.0, geom_before);
    let diff_toolbar = state.0.controller.try_borrow().is_ok_and(|c| c.is_diff_toolbar_active());
    state.0.shell.reconcile_active_input_with_diff(diff_toolbar);
    let _ = crate::workbench_app::input::explorer_view::reconcile(&mut state.0);
    let impact_after = super::impact::ImpactSnapshot::capture(&state.0);
    super::impact::classify_message_impact(&impact_msg, &impact_before, &impact_after)
        .record_topics(transaction);
    Ok(())
}

/// Applies stripe visibility, placement, and overflow messages as presentation-only changes.
fn reduce_panel_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::ToggleLeftPanel(panel) => toggle_in_area(state, panel, DockArea::Left),
        WorkbenchMsg::ToggleRightPanel(panel) => toggle_in_area(state, panel, DockArea::Right),
        WorkbenchMsg::ToggleBottomPanel(panel) => toggle_in_area(state, panel, DockArea::Bottom),
        WorkbenchMsg::HidePanel(panel) => {
            if panel == PanelId::Terminal {
                let _ = with_controller(state, |c| { c.detach_terminal_view(); Ok(()) });
                if state.shell.active_input == ActiveInput::Terminal { state.shell.active_input = ActiveInput::Editor; }
            }
            state.shell.hide_panel(panel);
            Ok(())
        }
        WorkbenchMsg::RestorePanel(panel) => {
            state.shell.restore_panel(panel);
            Ok(())
        }
        WorkbenchMsg::MovePanel(panel, area) => {
            if panel == PanelId::Terminal {
                let _ = with_controller(state, |controller| {
                    controller.detach_terminal_view();
                    Ok(())
                });
            }
            state.shell.move_panel(panel, area);
            if panel == PanelId::Search && state.shell.is_active(PanelId::Search) {
                state.shell.active_input = ActiveInput::Search;
            } else if panel == PanelId::Commit && state.shell.is_active(PanelId::Commit) {
                state.shell.active_input = ActiveInput::Commit;
            } else if panel == PanelId::Terminal && state.shell.is_active(PanelId::Terminal) {
                let command = state.shell.settings.terminal_shell.command();
                crate::workbench_app::sync_terminal_geometry_for_state(state);
                let _ = with_controller(state, |c| c.ensure_default_terminal(command));
                state.shell.active_input = ActiveInput::Terminal;
            }
            Ok(())
        }
        WorkbenchMsg::ToggleOverflow(zone) => {
            state.shell.close_popup();
            state.shell.overflow_zone = (state.shell.overflow_zone != Some(zone)).then_some(zone);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Applies registry-backed file, tab, split, and preview messages with focus hygiene.
fn reduce_document_message(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::OpenFile(id) => {
            state.shell.close_popup(); state.shell.preview_active = false;
            state.shell.active_input = ActiveInput::Editor;
            let res = super::reduce_tools::open_file(state, id);
            super::git_log_lsp::sync_lsp_active_doc(state);
            super::explorer_click::auto_reveal_active_file(state); res
        }
        WorkbenchMsg::OpenLocation(id) => {
            state.shell.close_popup(); state.shell.preview_active = false;
            state.shell.active_input = ActiveInput::Editor;
            super::reduce_tools::open_location(state, id)
        }
        WorkbenchMsg::ToggleDir(id) => super::explorer_click::toggle_directory(state, id),
        WorkbenchMsg::ActivateTab(view) => {
            state.shell.close_popup(); state.shell.preview_active = false;
            state.shell.active_input = ActiveInput::Editor;
            state.shell.w6.tabs_ui.reveal_active_tab(Some(view.raw()));
            let switching = state.controller.try_borrow().is_ok_and(|c| c.active_view_id() != Some(view));
            if switching { super::search_quick_open::record_current_nav_origin(state); }
            let mut opened_path = None;
            let auto_save = state.shell.settings.auto_save;
            let res = with_controller(state, |c| {
                let prev_doc = c.active_tab().map(kode_core::services::DocumentEntry::document_id);
                if c.is_diff_toolbar_active() { c.git_log_mut().close_diff(); c.sync_diff_active(); }
                opened_path = c.display_path_for_view(view);
                let out = c.activate_view(view);
                if auto_save && let Some(prev) = prev_doc && Some(prev) != c.active_tab().map(kode_core::services::DocumentEntry::document_id) {
                    let _ = c.auto_save_on_tab_switch(prev);
                }
                out
            });
            if let Some(p) = opened_path { state.shell.w6.quick_open.mru.record_file(&p); }
            if switching && res.is_ok() { super::search_quick_open::record_post_nav_location(state); }
            super::explorer_click::auto_reveal_active_file(state);
            super::git_log_lsp::sync_lsp_active_doc(state); res
        }
        WorkbenchMsg::CloseTab(view) => {
            state.shell.tab_overflow_page = 0;
            state.shell.preview_active = false;
            crate::workbench_app::tabs_state::reopen::close_view_and_record(state, view, None)
        }
        WorkbenchMsg::CollapseAllDirs => {
            state.shell.close_popup();
            with_controller(state, |c| { c.collapse_all_directories(); Ok(()) })
        }
        WorkbenchMsg::RefreshExplorer => {
            state.shell.close_popup();
            with_controller(state, KodeWorkbench::refresh_workspace)
        }
        WorkbenchMsg::LocateActiveFile => super::explorer_click::locate_active_file(state),
        WorkbenchMsg::NewTab => {
            state.shell.active_input = ActiveInput::Editor;
            with_controller(state, KodeWorkbench::new_untitled)
        }
        WorkbenchMsg::SplitEditor => {
            state.shell.active_input = ActiveInput::Editor;
            with_controller(state, KodeWorkbench::open_active_in_secondary_split)
        }
        WorkbenchMsg::SplitRight | WorkbenchMsg::SplitDown | WorkbenchMsg::CloseSplit | WorkbenchMsg::MoveTabToOtherPane | WorkbenchMsg::FocusNextPane | WorkbenchMsg::FocusPrevPane => reduce_split_message(state, message),
        WorkbenchMsg::TogglePreview => {
            if state.shell.preview_active {
                state.shell.preview_active = false;
                with_controller(state, |c| { c.clear_preview(); Ok(()) })
            } else {
                with_controller(state, KodeWorkbench::preview_active_markdown)?;
                state.shell.preview_active = true;
                state.shell.w6.close_find();
                if state.shell.active_input == ActiveInput::EditorFind { state.shell.active_input = ActiveInput::Editor; }
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

/// Applies appearance and editor-return preferences without touching document domains.
fn reduce_settings_message(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::ToggleSettings => {
            if state.shell.settings_open {
                super::settings_h3::settings_draft::cancel(state);
            } else {
                super::settings_h3::settings_draft::open(state);
            }
        }
        WorkbenchMsg::SetSettingsCategory(index) => {
            super::settings_h3::settings_draft::select_legacy(state, index);
        }
        WorkbenchMsg::SetTheme(theme) => {
            if state.shell.settings_open {
                super::settings_h3::settings_draft::preview_polarity(state, theme);
                return Ok(());
            }
            let (polarity, preset) = (
                if matches!(theme, crate::workbench_app::theme::UiTheme::Light) { "\"light\"" } else { "\"dark\"" },
                theme.preset(),
            );
            state.shell.settings.apply_jsonc_update("workbench.theme", polarity)?;
            state.shell.settings.apply_jsonc_update("workbench.themeId", &format!("\"{}\"", preset.id()))?;
            state.shell.theme = theme;
            state.shell.settings.theme = theme;
            state.shell.settings.v5.selected_theme_id = preset.id().to_owned();
            state.shell.close_popup();
        }
        WorkbenchMsg::ReturnToEditor => {
            state.shell.bottom.open = false;
            state.shell.active_input = ActiveInput::Editor;
        }
        _ => {}
    }
    Ok(())
}

/// Applies search text and option messages through one generation-aware path.
/// Applies terminal lifecycle actions after syncing active-dock geometry before spawn.
fn reduce_terminal_session_message(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::NewTerminal => {
            let command = state.shell.settings.terminal_shell.command();
            state.shell.activate_panel(PanelId::Terminal);
            state.shell.active_input = ActiveInput::Terminal;
            crate::workbench_app::sync_terminal_geometry_for_state(state);
            with_controller(state, |controller| controller.open_terminal(command))
        }
        WorkbenchMsg::CloseTerminal => {
            let mut empty = false;
            let res = with_controller(state, |c| { c.close_terminal(); empty = c.terminal_slot().open_count() == 0; Ok(()) });
            if empty && state.shell.active_input == ActiveInput::Terminal { state.shell.active_input = ActiveInput::Editor; }
            res
        }
        WorkbenchMsg::SwitchTerminalSession(raw_id) => {
            state.shell.active_input = ActiveInput::Terminal;
            with_controller(state, |controller| {
                let id = kode_terminal::TerminalSessionId::new(raw_id);
                let _ = controller.switch_terminal_session(id);
                Ok(())
            })
        }
        _ => Ok(()),
    }
}

fn reduce_search_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::ToggleSearchCase => {
            state.shell.search_case_sensitive = !state.shell.search_case_sensitive;
            run_search(state)
        }
        WorkbenchMsg::ToggleSearchWholeWord => {
            state.shell.search_whole_word = !state.shell.search_whole_word;
            run_search(state)
        }
        WorkbenchMsg::ToggleSearchRegex => {
            state.shell.search_regex = !state.shell.search_regex;
            run_search(state)
        }
        WorkbenchMsg::RunSearch => run_search(state),
        _ => Ok(()),
    }
}

/// Ignores stale stripe bindings after a panel has moved to another dock.
fn toggle_in_area(
    state: &mut WorkbenchState,
    panel: PanelId,
    area: DockArea,
) -> Result<(), String> {
    if state.shell.placement(panel).zone.dock_area() == area {
        let was_active_terminal = panel == PanelId::Terminal && state.shell.is_active(panel);
        if was_active_terminal {
            let _ = with_controller(state, |controller| {
                controller.detach_terminal_view();
                Ok(())
            });
        }
        state.shell.toggle_panel(panel);
        if panel == PanelId::Search && state.shell.is_active(PanelId::Search) {
            state.shell.active_input = ActiveInput::Search;
        } else if panel == PanelId::Commit && state.shell.is_active(PanelId::Commit) {
            state.shell.active_input = ActiveInput::Commit;
            let _ = with_controller(state, |c| { c.ensure_commit_metadata_loaded(); Ok(()) });
        } else if panel == PanelId::Git && state.shell.is_active(PanelId::Git) {
            let _ = with_controller(state, |c| { c.ensure_git_log_loaded(); Ok(()) });
        } else if panel == PanelId::Terminal && state.shell.is_active(PanelId::Terminal) {
            let command = state.shell.settings.terminal_shell.command();
            crate::workbench_app::sync_terminal_geometry_for_state(state);
            let _ = with_controller(state, |c| c.ensure_default_terminal(command));
            state.shell.active_input = ActiveInput::Terminal;
        } else if was_active_terminal || (state.shell.active_input == ActiveInput::Terminal && !state.shell.is_active(PanelId::Terminal)) {
            state.shell.active_input = ActiveInput::Editor;
        }
    }
    Ok(())
}

/// Borrows the existing controller without panicking if a host callback is reentrant.
pub(super) fn controller_mut(state: &WorkbenchState) -> Result<RefMut<'_, KodeWorkbench>, String> {
    state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
}

/// Runs one controller transaction and preserves its error as visible recovery feedback.
pub(super) fn with_controller(
    state: &WorkbenchState,
    action: impl FnOnce(&mut KodeWorkbench) -> Result<(), String>,
) -> Result<(), String> {
    let mut controller = controller_mut(state)?;
    action(&mut controller)
}

fn run_search(state: &mut WorkbenchState) -> Result<(), String> {
    super::explorer_tabs_ops::reset_search_replace_state(state);
    crate::workbench_app::input::restart_search(state);
    Ok(())
}

/// Negotiates a normal close request and queues destruction only after explicit approval.
fn window_action(
    state: &mut WorkbenchState,
    action: WindowAction,
    transaction: &mut Tx,
) -> Result<(), String> {
    state.shell.close_popup();
    if action == WindowAction::Close {
        let decision = {
            let mut controller = controller_mut(state)?;
            controller.resolve_close(false)
        };
        return queue_close_if_allowed(state.window_id, decision, action, transaction);
    }
    if state.window_id.is_defined() {
        let command = match action {
            WindowAction::Minimize => PlatformCommand::MinimizeWindow {
                window: state.window_id,
            },
            WindowAction::Maximize => PlatformCommand::ToggleMaximizeWindow {
                window: state.window_id,
            },
            WindowAction::Close => return Ok(()),
        };
        state.pending_commands.push(command);
        return Ok(());
    }
    state.shell.notice = Some(format!(
        "Native {:?} command skipped because window handle is invalid", // I18N-ALLOW: internal invalid HWND diagnostic
        action
    ));
    Ok(())
}

/// Saves the pending tab (or all dirty file-backed docs for window close) before approving close.
fn save_and_approve_close(state: &WorkbenchState, transaction: &mut Tx) -> Result<(), String> {
    {
        let mut controller = controller_mut(state)?;
        if controller.pending_close_tab().is_some() {
            let closed = controller.save_pending_close_tab()?;
            return if closed {
                Ok(())
            } else {
                Err("Save or discard the pending tab before closing".to_string())
            };
        }
        let report = controller.evaluate_close();
        if !report.dirty_documents().is_empty() {
            controller.save_dirty_file_backed_documents()?;
            let refreshed = controller.evaluate_close();
            if !refreshed.dirty_documents().is_empty()
                || !refreshed.pending_publications().is_empty()
            {
                let _ = controller.resolve_close(false);
                return Err(
                    "Save every dirty document and finish publication before closing".to_string(),
                );
            }
        }
    }
    approve_close(state, transaction)
}

/// Validates the target window handle before persisting discard barriers for owned streams.
fn discard_and_approve_close(state: &WorkbenchState, transaction: &mut Tx) -> Result<(), String> {
    if !state.window_id.is_defined() {
        return Err("native window handle is unavailable".to_string());
    }
    let decision = {
        let mut controller = controller_mut(state)?;
        controller.discard_and_approve_close()?
    };
    queue_close_if_allowed(state.window_id, decision, WindowAction::Close, transaction)
}

/// Consumes an existing veto report only after confirming no new blockers appeared.
fn approve_close(state: &WorkbenchState, transaction: &mut Tx) -> Result<(), String> {
    let decision = {
        let mut controller = controller_mut(state)?;
        controller.approve_pending_close()
    };
    queue_close_if_allowed(state.window_id, decision, WindowAction::Close, transaction)
}

/// Emits a full-fidelity window identity as an effect payload after validation.
fn queue_close_if_allowed(window: WindowId, decision: CloseDecision, action: WindowAction, transaction: &mut Tx) -> Result<(), String> {
    if decision == CloseDecision::Veto { return Ok(()); }
    if !window.is_defined() { return Err("native window handle is unavailable".to_string()); }
    transaction.effect(Effect::new(action.effect_tag(), window.raw()));
    Ok(())
}

/// Dispatches split-pane commands to `KodeWorkbench` while keeping editor focus active.
fn reduce_split_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    state.shell.active_input = ActiveInput::Editor;
    match message {
        WorkbenchMsg::SplitRight => with_controller(state, KodeWorkbench::split_right), WorkbenchMsg::SplitDown => with_controller(state, KodeWorkbench::split_down),
        WorkbenchMsg::CloseSplit => with_controller(state, KodeWorkbench::close_split), WorkbenchMsg::MoveTabToOtherPane => with_controller(state, KodeWorkbench::move_active_tab_to_other_pane),
        WorkbenchMsg::FocusNextPane => with_controller(state, KodeWorkbench::focus_next_pane), WorkbenchMsg::FocusPrevPane => with_controller(state, KodeWorkbench::focus_prev_pane), _ => Ok(()),
    }
}
