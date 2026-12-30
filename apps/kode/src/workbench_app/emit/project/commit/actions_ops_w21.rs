// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 21 Commit panel action executors (Jump to Source, Last Commit recall, history cycling,
//! pre-commit checks toggle, and Commit options menu).

use super::actions::CommitE2Msg;
use super::menus::CommitMenuKind;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// Dispatches Wave 21 toolbar and composer actions; returns `None` for other variants.
pub(super) fn try_reduce_w21_msg(
    state: &mut WorkbenchState,
    msg: CommitE2Msg,
) -> Option<Result<(), String>> {
    match msg {
        CommitE2Msg::OpenSelectedSource => Some(open_selected_file_source(state)),
        CommitE2Msg::RecallLastCommit => Some(recall_last_commit_message(state)),
        CommitE2Msg::CycleMessageHistory => Some(cycle_message_history(state)),
        CommitE2Msg::ToggleReformatChecks => {
            state.shell.commit_composer.reformat_changed =
                !state.shell.commit_composer.reformat_changed;
            Ok(())
        }
        .into(),
        CommitE2Msg::ToggleCommitOptions => {
            state.shell.commit_drawers.active_menu =
                if state.shell.commit_drawers.active_menu == CommitMenuKind::More {
                    CommitMenuKind::None
                } else {
                    CommitMenuKind::More
                };
            Some(Ok(()))
        }
        _ => None,
    }
}

/// Opens the editable source file for the currently selected (or first changed) Commit entry.
pub(super) fn open_selected_file_source(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    let selected = state
        .shell
        .commit_drawers
        .tree_nav
        .selected_path()
        .map(str::to_owned);
    let root = state
        .controller
        .try_borrow()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .workspace_root_str();
    let entries = kode_git::GitCliRepo::open(std::path::Path::new(&root))
        .ok()
        .and_then(|repo| repo.status().ok())
        .map(|snap| kode_git::build_change_entries(snap.entries()))
        .unwrap_or_default();
    let target = selected
        .filter(|path| entries.iter().any(|e| e.path() == path))
        .or_else(|| entries.first().map(|e| e.path().to_owned()));
    if let Some(rel_path) = target {
        state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?
            .open_file(&rel_path)?;
        state.shell.commit_drawers.tree_nav.select_path(&rel_path);
    }
    Ok(())
}

/// Loads the most recent commit message into the composer from history or `HEAD`.
pub(super) fn recall_last_commit_message(state: &mut WorkbenchState) -> Result<(), String> {
    let candidate = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.head_commit_message())
        .or_else(|| state.shell.commit_composer.last_message().map(str::to_owned))
        .or_else(|| {
            state
                .shell
                .commit_composer
                .undo_snapshot
                .as_ref()
                .and_then(|snap| snap.head_subject.clone())
        });
    if let Some(msg) = candidate {
        let trimmed = msg.trim();
        if !trimmed.is_empty() {
            state.shell.commit_composer.replace_all(trimmed, 0);
            state.shell.commit_message = trimmed.to_owned();
            state.shell.active_input = ActiveInput::Commit;
        }
    }
    Ok(())
}

/// Cycles backward through commit message history or falls back to recalling `HEAD` message.
pub(super) fn cycle_message_history(state: &mut WorkbenchState) -> Result<(), String> {
    if state.shell.commit_composer.recall_history_prev(0) {
        state.shell.commit_message = state.shell.commit_composer.text().to_owned();
        state.shell.active_input = ActiveInput::Commit;
        return Ok(());
    }
    recall_last_commit_message(state)
}
