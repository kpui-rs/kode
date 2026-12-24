// @author kongweiguang

//! Synchronous workbench reduction over shell state and existing product domains.

use std::cell::RefMut;

use kode_core::search::SearchQuery;
use kpui::prelude::{CloseDecision, Effect, ReduceError, TopicId, Tx, ValueState, WindowId};

use super::{WindowAction, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::shell_state::{CommitGroup, DockArea};

/// Applies one typed action and declares the single shell topic changed for frame invalidation.
pub(crate) fn reduce_workbench(
    state: &mut ValueState<WorkbenchState>,
    message: WorkbenchMsg,
    transaction: &mut Tx,
) -> Result<(), ReduceError> {
    state.0.shell.notice = None;
    let result = match message {
        message @ (WorkbenchMsg::ToggleLeftPanel(_)
        | WorkbenchMsg::ToggleRightPanel(_)
        | WorkbenchMsg::ToggleBottomPanel(_)) => reduce_panel_message(&mut state.0, message),
        message @ (WorkbenchMsg::OpenFile(_)
        | WorkbenchMsg::ToggleDir(_)
        | WorkbenchMsg::ActivateTab(_)
        | WorkbenchMsg::CloseTab(_)
        | WorkbenchMsg::CollapseAllDirs
        | WorkbenchMsg::RefreshExplorer
        | WorkbenchMsg::LocateActiveFile) => reduce_document_message(&state.0, message),
        message @ (WorkbenchMsg::ToggleSettings
        | WorkbenchMsg::SetSettingsCategory(_)
        | WorkbenchMsg::SetTheme(_)
        | WorkbenchMsg::ReturnToEditor) => reduce_settings_message(&mut state.0, message),
        WorkbenchMsg::CloseVetoCancel => with_controller(&state.0, |controller| {
            controller.cancel_pending_close();
            Ok(())
        }),
        WorkbenchMsg::CloseVetoApprove => approve_close(&state.0, transaction),
        WorkbenchMsg::SaveAndApproveClose => save_and_approve_close(&state.0, transaction),
        WorkbenchMsg::WindowAction(action) => window_action(&mut state.0, action, transaction),
        message @ (WorkbenchMsg::HidePanel(_)
        | WorkbenchMsg::RestorePanel(_)
        | WorkbenchMsg::MovePanel(_, _)
        | WorkbenchMsg::ToggleOverflow(_)) => reduce_panel_message(&mut state.0, message),
        WorkbenchMsg::NewTerminal => {
            state
                .0
                .shell
                .activate_panel(crate::workbench_app::shell_state::PanelId::Terminal);
            with_controller(&state.0, |controller| controller.open_terminal("cmd.exe"))
        }
        WorkbenchMsg::CloseTerminal => with_controller(&state.0, |controller| {
            controller.close_terminal();
            Ok(())
        }),
        message @ (WorkbenchMsg::SetSearchQuery(_)
        | WorkbenchMsg::ToggleSearchCase
        | WorkbenchMsg::ToggleSearchWholeWord
        | WorkbenchMsg::ToggleSearchRegex
        | WorkbenchMsg::RunSearch
        | WorkbenchMsg::SetCommitMessage(_)) => reduce_search_message(&mut state.0, message),
        message @ (WorkbenchMsg::NewTab
        | WorkbenchMsg::SplitEditor
        | WorkbenchMsg::TogglePreview) => reduce_document_message(&state.0, message),
        message @ (WorkbenchMsg::NewFile
        | WorkbenchMsg::NewFolder
        | WorkbenchMsg::CommitStub
        | WorkbenchMsg::GroupByStatus
        | WorkbenchMsg::GroupByDir
        | WorkbenchMsg::GroupByFlat
        | WorkbenchMsg::GitLog
        | WorkbenchMsg::GitConsole
        | WorkbenchMsg::ProblemsCurrent
        | WorkbenchMsg::ProblemsProject) => reduce_tool_message(&mut state.0, message),
        WorkbenchMsg::Noop => Ok(()),
    };
    if let Err(error) = result {
        state.0.shell.notice = Some(error);
    }
    transaction.changed(TopicId(1));
    Ok(())
}

/// Applies stripe visibility, placement, and overflow messages as presentation-only changes.
fn reduce_panel_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::ToggleLeftPanel(panel) => toggle_in_area(state, panel, DockArea::Left),
        WorkbenchMsg::ToggleRightPanel(panel) => toggle_in_area(state, panel, DockArea::Right),
        WorkbenchMsg::ToggleBottomPanel(panel) => toggle_in_area(state, panel, DockArea::Bottom),
        WorkbenchMsg::HidePanel(panel) => {
            state.shell.hide_panel(panel);
            Ok(())
        }
        WorkbenchMsg::RestorePanel(panel) => {
            state.shell.restore_panel(panel);
            Ok(())
        }
        WorkbenchMsg::MovePanel(panel, area) => {
            state.shell.move_panel(panel, area);
            Ok(())
        }
        WorkbenchMsg::ToggleOverflow(zone) => {
            state.shell.overflow_zone = (state.shell.overflow_zone != Some(zone)).then_some(zone);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Applies registry-backed file, tab, split, and preview messages.
fn reduce_document_message(state: &WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::OpenFile(id) => open_file(state, id),
        WorkbenchMsg::ToggleDir(id) => toggle_directory(state, id),
        WorkbenchMsg::ActivateTab(view) => {
            with_controller(state, |controller| controller.activate_view(view))
        }
        WorkbenchMsg::CloseTab(view) => {
            with_controller(state, |controller| controller.close_view(view))
        }
        WorkbenchMsg::CollapseAllDirs => with_controller(state, |controller| {
            controller.collapse_all_directories();
            Ok(())
        }),
        WorkbenchMsg::RefreshExplorer => with_controller(state, KodeWorkbench::refresh_workspace),
        WorkbenchMsg::LocateActiveFile => with_controller(state, KodeWorkbench::locate_active_file),
        WorkbenchMsg::NewTab => with_controller(state, KodeWorkbench::new_untitled),
        WorkbenchMsg::SplitEditor => with_controller(state, KodeWorkbench::split_active),
        WorkbenchMsg::TogglePreview => {
            with_controller(state, KodeWorkbench::preview_active_markdown)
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
            state.shell.settings_open = !state.shell.settings_open;
            state.shell.settings_category = 0;
        }
        WorkbenchMsg::SetSettingsCategory(index) => {
            state.shell.settings_category = index.min(8);
        }
        WorkbenchMsg::SetTheme(theme) => state.shell.theme = theme,
        WorkbenchMsg::ReturnToEditor => state.shell.bottom.open = false,
        _ => {}
    }
    Ok(())
}

/// Applies search text and option messages through one generation-aware path.
fn reduce_search_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::SetSearchQuery(id) => set_search_query(state, id),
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
        WorkbenchMsg::SetCommitMessage(id) => set_commit_message(state, id),
        _ => Ok(()),
    }
}

/// Applies independent tool subtabs and explicit Wave 5 stubs.
fn reduce_tool_message(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::NewFile => Err("New File requires a validated path input".to_string()),
        WorkbenchMsg::NewFolder => Err("New Folder requires a validated path input".to_string()),
        WorkbenchMsg::CommitStub => {
            state.shell.notice = Some("Commit actions are reserved for WP-G2".to_string());
            Ok(())
        }
        WorkbenchMsg::GroupByStatus => {
            state.shell.commit_group = CommitGroup::Status;
            Ok(())
        }
        WorkbenchMsg::GroupByDir => {
            state.shell.commit_group = CommitGroup::Directory;
            Ok(())
        }
        WorkbenchMsg::GroupByFlat => {
            state.shell.commit_group = CommitGroup::Flat;
            Ok(())
        }
        WorkbenchMsg::GitLog => {
            state.shell.git_console = false;
            Ok(())
        }
        WorkbenchMsg::GitConsole => {
            state.shell.git_console = true;
            Ok(())
        }
        WorkbenchMsg::ProblemsCurrent => {
            state.shell.problems_project = false;
            Ok(())
        }
        WorkbenchMsg::ProblemsProject => {
            state.shell.problems_project = true;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Ignores stale stripe bindings after a panel has moved to another dock.
fn toggle_in_area(
    state: &mut WorkbenchState,
    panel: crate::workbench_app::shell_state::PanelId,
    area: DockArea,
) -> Result<(), String> {
    if state.shell.placement(panel).zone.dock_area() == area {
        state.shell.toggle_panel(panel);
    }
    Ok(())
}

/// Borrows the existing controller without panicking if a host callback is reentrant.
fn controller_mut(state: &WorkbenchState) -> Result<RefMut<'_, KodeWorkbench>, String> {
    state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
}

/// Runs one controller transaction and preserves its error as visible recovery feedback.
fn with_controller(
    state: &WorkbenchState,
    action: impl FnOnce(&mut KodeWorkbench) -> Result<(), String>,
) -> Result<(), String> {
    let mut controller = controller_mut(state)?;
    action(&mut controller)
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

fn open_file(state: &WorkbenchState, id: u64) -> Result<(), String> {
    let path = interned_path(state, id)?;
    with_controller(state, |controller| controller.open_file(&path).map(|_| ()))
}

fn toggle_directory(state: &WorkbenchState, id: u64) -> Result<(), String> {
    let path = interned_path(state, id)?;
    with_controller(state, |controller| {
        controller.toggle_directory(&path).map(|_| ())
    })
}

/// Resolves and applies one interned search input value before starting its generation.
fn set_search_query(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    let query = interned_path(state, id)?;
    state.shell.search_query = query;
    run_search(state)
}

/// Resolves and applies one interned Commit message without creating a Git transaction.
fn set_commit_message(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    state.shell.commit_message = interned_path(state, id)?;
    Ok(())
}

/// Starts or clears a generation using the current Aa, whole-word, and regex toggles.
fn run_search(state: &WorkbenchState) -> Result<(), String> {
    let shell = &state.shell;
    let query = SearchQuery::new(shell.search_query.clone())
        .with_case_sensitive(shell.search_case_sensitive)
        .with_whole_word(shell.search_whole_word)
        .with_regex(shell.search_regex);
    with_controller(state, |controller| controller.search_with_options(query))
}

/// Negotiates a normal close request and queues destruction only after explicit approval.
fn window_action(
    state: &mut WorkbenchState,
    action: WindowAction,
    transaction: &mut Tx,
) -> Result<(), String> {
    if action == WindowAction::Close {
        let decision = with_close_decision(state, false)?;
        return queue_close_if_allowed(state.window_id, decision, action, transaction);
    }
    state.shell.notice = Some(format!(
        "Native {:?} effect queued for a capable host adapter",
        action
    ));
    queue_close_if_allowed(state.window_id, CloseDecision::Allow, action, transaction)
}

/// Saves through the existing command, then approves only when no dirty document or publication remains.
fn save_and_approve_close(state: &WorkbenchState, transaction: &mut Tx) -> Result<(), String> {
    {
        let mut controller = controller_mut(state)?;
        controller.execute_command("kode.save")?;
        let report = controller.evaluate_close();
        if !report.dirty_documents().is_empty() || !report.pending_publications().is_empty() {
            let _ = controller.resolve_close(false);
            return Err(
                "Save every dirty document and finish publication before closing".to_string(),
            );
        }
    }
    approve_close(state, transaction)
}

/// Consumes an existing veto report only when the user explicitly approves destruction.
fn approve_close(state: &WorkbenchState, transaction: &mut Tx) -> Result<(), String> {
    let decision = {
        let mut controller = controller_mut(state)?;
        controller.approve_pending_close()
    };
    queue_close_if_allowed(state.window_id, decision, WindowAction::Close, transaction)
}

fn with_close_decision(state: &WorkbenchState, approved: bool) -> Result<CloseDecision, String> {
    let mut controller = controller_mut(state)?;
    Ok(controller.resolve_close(approved))
}

/// Emits a full-fidelity window identity as an effect payload after validation.
fn queue_close_if_allowed(
    window: WindowId,
    decision: CloseDecision,
    action: WindowAction,
    transaction: &mut Tx,
) -> Result<(), String> {
    if decision == CloseDecision::Veto {
        return Ok(());
    }
    if !window.is_defined() {
        return Err("native window handle is unavailable".to_string());
    }
    transaction.effect(Effect::new(action.effect_tag(), window.raw()));
    Ok(())
}
