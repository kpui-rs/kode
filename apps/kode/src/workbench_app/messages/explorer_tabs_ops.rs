// @author kongweiguang
#![deny(unsafe_code)]

//! Live reducer handlers for Explorer ops (`F2` rename, Trash confirm, Cut/Copy/Paste)
//! and grouped Search / safe Global Replace.

use kode_core::i18n::ArgValue;
use kpui::platform::PlatformCommand;

use super::{WorkbenchMsg, WorkbenchState};
use crate::explorer::ops::EXPLORER_CONTEXT_MENU;
use crate::workbench_app::controller::explorer_ops::ExplorerMenuDispatch;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::shell_state::{ActiveInput, NewEntryPrompt, PanelId};

/// Handles Explorer rename/trash/clipboard and Search/Replace commands.
pub(super) fn try_reduce_w8_ops(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<Option<WorkbenchMsg>, String> {
    match message {
        WorkbenchMsg::ExplorerMenuAction(action_raw) => {
            reduce_explorer_action(state, action_raw)?;
            Ok(None)
        }
        WorkbenchMsg::ExplorerDrag(raw) => {
            super::explorer_drag::reduce_explorer_drag(state, raw)?;
            Ok(None)
        }
        WorkbenchMsg::ExplorerTrashConfirm => {
            confirm_explorer_trash(state)?;
            Ok(None)
        }
        WorkbenchMsg::ExplorerTrashCancel => {
            state.shell.w6.explorer_trash_confirm = None;
            let _ = super::reduce::with_controller(state, |c| {
                c.explorer_ops_mut().state_mut().cancel_trash();
                Ok(())
            });
            Ok(None)
        }
        other => try_reduce_search_ops(state, other),
    }
}

/// Synchronizes both the modal field selector and shell text sink when focusing a search box.
fn focus_modal_field(
    state: &mut WorkbenchState,
    field: crate::search_panel::modal_state::SearchModalField,
    input: ActiveInput,
) {
    state.shell.w6.search_view.modal.focused_field = field;
    state.shell.active_input = input;
}

/// Handles grouped search filtering, tree/flat view toggle, per-hit dismiss, and replace commands.
fn try_reduce_search_ops(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<Option<WorkbenchMsg>, String> {
    use crate::search_panel::modal_state::SearchModalField;
    match message {
        WorkbenchMsg::SearchFocusQuery => {
            focus_modal_field(state, SearchModalField::Query, ActiveInput::Search);
            Ok(None)
        }
        WorkbenchMsg::SearchFocusInclude => {
            state.shell.w6.search_view.filters.open = true;
            focus_modal_field(state, SearchModalField::Include, ActiveInput::SearchInclude);
            Ok(None)
        }
        WorkbenchMsg::SearchFocusExclude => {
            state.shell.w6.search_view.filters.open = true;
            focus_modal_field(state, SearchModalField::Exclude, ActiveInput::SearchExclude);
            Ok(None)
        }
        WorkbenchMsg::SearchFocusReplace => {
            state.shell.w6.search_view.replace.expanded = true;
            focus_modal_field(state, SearchModalField::Replace, ActiveInput::SearchReplace);
            Ok(None)
        }
        WorkbenchMsg::SearchCollapseAll => {
            collapse_all_search_groups(state);
            Ok(None)
        }
        WorkbenchMsg::SearchExpandAll => {
            state.shell.w6.search_view.tree.expand_all();
            Ok(None)
        }
        WorkbenchMsg::SearchToggleViewMode => {
            state.shell.w6.search_view.toggle_view_mode();
            Ok(None)
        }
        WorkbenchMsg::SearchDismissHit(loc_id) => {
            dismiss_search_hit(state, loc_id);
            Ok(None)
        }
        WorkbenchMsg::SearchDismissFile(path_id) => {
            dismiss_search_file(state, path_id);
            Ok(None)
        }
        WorkbenchMsg::SearchReplaceCurrent(loc_id) => {
            replace_single_search_hit(state, loc_id)?;
            Ok(None)
        }
        WorkbenchMsg::SearchReplaceAll => {
            prepare_global_replace(state)?;
            Ok(None)
        }
        WorkbenchMsg::SearchOpenInEditorTab => {
            let query = state.shell.search_query.clone();
            match state.controller.try_borrow_mut().map_err(|_| "controller busy".to_string()).and_then(|mut c| c.open_search_results_in_editor_tab(&query)) {
                Ok(()) => { state.shell.w6.find_in_files_open = false; state.shell.active_input = ActiveInput::Editor; }
                Err(err) => state.shell.notice = Some(err),
            }
            Ok(None)
        }
        WorkbenchMsg::SearchSetScope(idx) => {
            if let Some(scope) = crate::search_panel::modal_state::FindModalScope::ALL.get(idx as usize).copied() {
                state.shell.w6.search_view.modal.scope = scope;
                crate::workbench_app::input::restart_search(state);
            }
            Ok(None)
        }
        WorkbenchMsg::SearchConfirmReplaceAll => {
            execute_confirmed_global_replace(state)?;
            Ok(None)
        }
        WorkbenchMsg::SearchCancelReplaceAll => {
            state.shell.w6.pending_replace_snapshots.clear();
            state.shell.w6.search_view.replace.cancel_confirm();
            Ok(None)
        }
        other => Ok(Some(other)),
    }
}

/// Dispatches an Explorer context-menu item through `ExplorerOpsController`.
fn reduce_explorer_action(state: &mut WorkbenchState, action_raw: u64) -> Result<(), String> {
    let Some(target) = state.shell.w6.explorer_menu_target.take() else {
        return Ok(());
    };
    let Some(desc) = EXPLORER_CONTEXT_MENU
        .iter()
        .find(|d| d.action as u64 == action_raw)
    else {
        return Ok(());
    };
    let window = state.window_id;
    let is_dir = state.controller.try_borrow().ok().is_some_and(|c| {
        std::path::Path::new(&c.workspace_root_str())
            .join(&target)
            .is_dir()
    });
    let dispatch = {
        let mut c = super::reduce::controller_mut(state)?;
        let expected_gen = c.workspace_gen();
        let file_ops_clone = kode_core::workspace::FileOpLifecycle::new(std::path::PathBuf::from(
            c.workspace_root_str(),
        ));
        c.explorer_ops_mut()
            .state_mut()
            .open_context_menu(&target, is_dir, expected_gen)
            .map_err(|e| e.to_string())?;
        c.explorer_ops_mut()
            .execute_menu_action(&file_ops_clone, window, desc.action, expected_gen)
            .map_err(|e| e.to_string())?
    };
    apply_explorer_dispatch(state, dispatch, target, is_dir)
}

/// Applies the typed outcome returned by `ExplorerOpsController::execute_menu_action`.
fn apply_explorer_dispatch(
    state: &mut WorkbenchState,
    dispatch: ExplorerMenuDispatch,
    target: String,
    is_dir: bool,
) -> Result<(), String> {
    match dispatch {
        ExplorerMenuDispatch::OpenNewEntryPrompt { is_dir, base_dir } => {
            state.shell.new_entry_prompt = Some(NewEntryPrompt {
                is_dir,
                base_dir,
                input: String::new(),
                error: None,
            });
        }
        ExplorerMenuDispatch::RenameStarted => {
            let base_name = target.rsplit('/').next().unwrap_or(&target).to_owned();
            state.shell.w6.explorer_rename_prompt = Some((target, base_name));
        }
        ExplorerMenuDispatch::TrashConfirmationOpened => {
            state.shell.w6.explorer_trash_confirm = Some((target, is_dir));
        }
        ExplorerMenuDispatch::ClipboardStaged(mode) => {
            let key = match mode {
                crate::explorer::ops::ExplorerClipboardMode::Cut => "dialog-explorer-cut",
                crate::explorer::ops::ExplorerClipboardMode::Copy => "dialog-explorer-copied",
            };
            state.shell.w6.explorer_clipboard_count = 1;
            state.shell.w6.explorer_clipboard_cut =
                mode == crate::explorer::ops::ExplorerClipboardMode::Cut;
            state.shell.notice = Some(tr_args(key, &[("target", ArgValue::Str(&target))]));
        }
        ExplorerMenuDispatch::PasteCompleted(outcome) => {
            let rewrites = outcome.rewrites;
            super::reduce::with_controller(state, |c| {
                c.note_explorer_renames(&rewrites);
                c.apply_path_rewrites(&rewrites);
                c.invalidate_quick_open_index();
                c.refresh_workspace()
            })?;
            state.shell.notice = Some(tr_args(
                "dialog-explorer-pasted",
                &[("count", ArgValue::Int(outcome.applied.len() as i64))],
            ));
        }
        ExplorerMenuDispatch::CopyClipboardText(text) => {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
        }
        ExplorerMenuDispatch::OpenTerminalAt(abs_dir) => {
            let cmd = state.shell.settings.terminal_shell.command();
            state.shell.activate_panel(PanelId::Terminal);
            state.shell.active_input = ActiveInput::Terminal;
            crate::workbench_app::sync_terminal_geometry_for_state(state);
            let _ = super::reduce::with_controller(state, |c| {
                // Never overwrite global workspace_root; open or reuse strictly matching cwd.
                c.terminal_slot_mut()
                    .open_in_directory_preserving_root(cmd, &abs_dir)
                    .map(|_| ())
            });
        }
        ExplorerMenuDispatch::PlatformCommand(cmd) => {
            state.pending_commands.push(cmd);
        }
    }
    Ok(())
}

/// Executes the confirmed inline `F2` rename and rebinds open document paths.
pub(crate) fn confirm_explorer_rename(state: &mut WorkbenchState) -> Result<(), String> {
    let Some((_, draft)) = state.shell.w6.explorer_rename_prompt.take() else { return Ok(()); };
    crate::workbench_app::emit::project::explorer::set_inline_name_mirror(None);
    let mut c = super::reduce::controller_mut(state)?;
    let expected_gen = c.workspace_gen();
    let file_ops = kode_core::workspace::FileOpLifecycle::new(std::path::PathBuf::from(
        c.workspace_root_str(),
    ));
    c.explorer_ops_mut().state_mut().update_rename_draft(draft);
    let rewrite = c
        .explorer_ops_mut()
        .confirm_rename(&file_ops, expected_gen)
        .map_err(|e| e.to_string())?;
    if let Some(rw) = rewrite {
        c.note_explorer_renames(std::slice::from_ref(&rw));
        c.apply_path_rewrites(&[rw]);
    }
    c.invalidate_quick_open_index();
    c.refresh_workspace()?;
    Ok(())
}

/// Executes the confirmed OS Recycle Bin move, escalating strictly on `TrashOutcome::Unavailable`.
pub(crate) fn confirm_explorer_trash(state: &mut WorkbenchState) -> Result<(), String> {
    use crate::workbench_app::emit::statusbar::pickers::PermanentDeleteConfirmState;

    let _ = state.shell.w6.explorer_trash_confirm.take();
    let (expected_gen, outcome) = {
        let mut c = super::reduce::controller_mut(state)?;
        let expected_gen = c.workspace_gen();
        (expected_gen, c.attempt_explorer_trash(expected_gen))
    };
    match outcome {
        Ok(Ok(trashed)) => {
            state.shell.notice = Some(tr_args(
                "dialog-explorer-trashed",
                &[("path", ArgValue::Str(&trashed))],
            ));
            Ok(())
        }
        Ok(Err((path, is_dir))) => {
            state.shell.statusbar_picker.permanent_delete_confirm =
                Some(PermanentDeleteConfirmState {
                    path,
                    is_dir,
                    expected_gen,
                    focused_cancel: true,
                });
            state.shell.notice = Some(
                "Recycle Bin is unavailable on this volume; confirm permanent delete or cancel"
                    .to_string(),
            );
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// Captures `(workspace_gen, file_id, content_hash)` snapshots and opens Replace confirmation.
fn prepare_global_replace(state: &mut WorkbenchState) -> Result<(), String> {
    let (snapshots, issues) = {
        let c = super::reduce::controller_mut(state)?;
        let ws_gen = c.workspace_gen();
        let targets = c.grouped_replace_targets();
        c.capture_global_replace_snapshots(ws_gen, targets)
    };
    let file_count = snapshots.len();
    let match_count: usize = snapshots.iter().map(|s| s.matches.len()).sum();
    if file_count == 0 {
        state.shell.notice = Some(if issues.is_empty() {
            tr("dialog-replace-no-matches")
        } else {
            tr_args(
                "dialog-replace-prepare-skipped",
                &[("count", ArgValue::Int(issues.len() as i64))],
            )
        });
        return Ok(());
    }
    let replacement = state.shell.w6.search_view.replace.replacement.clone();
    let preview =
        crate::search_panel::replace::preview::build_replace_preview(&snapshots, &replacement);
    state.shell.w6.search_view.replace.preview = Some(preview);
    state.shell.w6.pending_replace_snapshots = snapshots;
    if state
        .shell
        .w6
        .search_view
        .replace
        .request_replace_all(file_count, match_count)
    {
        return execute_confirmed_global_replace(state);
    }
    Ok(())
}

/// Clears stale replace snapshots and dims prior results when a new search generation begins.
pub(super) fn reset_search_replace_state(state: &mut WorkbenchState) {
    state.shell.w6.pending_replace_snapshots.clear();
    state.shell.w6.search_view.replace.preview = None;
    state.shell.w6.search_view.begin_refresh();
}

/// Collapses every file group currently present in the active global search hits.
fn collapse_all_search_groups(state: &mut WorkbenchState) {
    let paths: Vec<String> = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| c.view_search_hit_paths())
        .unwrap_or_default();
    state
        .shell
        .w6
        .search_view
        .tree
        .collapse_all(paths.iter().map(String::as_str));
}

/// Dismisses one individual search hit from visible results.
fn dismiss_search_hit(state: &mut WorkbenchState, loc_id: u64) {
    if let Some(target) = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get_location(loc_id).cloned())
    {
        state
            .shell
            .w6
            .search_view
            .dismiss_hit(&target.path, target.line, target.col);
    }
}

/// Dismisses one file group from visible search results.
fn dismiss_search_file(state: &mut WorkbenchState, path_id: u64) {
    if let Some(path) = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
    {
        state.shell.w6.search_view.dismiss_file(&path);
    }
}

/// Replaces one individual search hit with CAS validation or undo-safe open-buffer mutation.
fn replace_single_search_hit(state: &mut WorkbenchState, loc_id: u64) -> Result<(), String> {
    let Some(target) = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get_location(loc_id).cloned())
    else {
        return Ok(());
    };
    let replacement = state.shell.w6.search_view.replace.replacement.clone();
    let action = {
        let mut c = super::reduce::controller_mut(state)?;
        let action = c.replace_single_hit(&target.path, target.line, target.col, &replacement)?;
        let _ = c.refresh_workspace();
        c.invalidate_quick_open_index();
        action
    };
    match &action {
        kode_core::search::ReplaceReloadAction::ReloadedClean(path) => {
            state
                .shell
                .w6
                .search_view
                .dismiss_hit(path, target.line, target.col);
            state.shell.notice = Some(tr_args(
                "dialog-replace-one-done",
                &[("path", ArgValue::Str(path))],
            ));
        }
        kode_core::search::ReplaceReloadAction::ConflictDirtyBuffer { path, .. } => {
            state.shell.notice = Some(tr_args(
                "dialog-replace-dirty-conflict",
                &[("path", ArgValue::Str(path))],
            ));
        }
        kode_core::search::ReplaceReloadAction::SkippedExternalModified(path) => {
            state.shell.notice = Some(tr_args(
                "dialog-replace-external-skipped",
                &[("path", ArgValue::Str(path))],
            ));
        }
        kode_core::search::ReplaceReloadAction::Failed { path, reason } => {
            state.shell.notice = Some(tr_args(
                "dialog-replace-failed",
                &[
                    ("path", ArgValue::Str(path)),
                    ("reason", ArgValue::Str(reason)),
                ],
            ));
        }
    }
    state.shell.w6.search_view.record_reload_actions(vec![action]);
    Ok(())
}

/// Runs verified global replace after explicit confirmation and reports partial failures honestly.
fn execute_confirmed_global_replace(state: &mut WorkbenchState) -> Result<(), String> {
    let snapshots = std::mem::take(&mut state.shell.w6.pending_replace_snapshots);
    if snapshots.is_empty() {
        state.shell.w6.search_view.replace.cancel_confirm();
        return Ok(());
    }
    let replacement = state.shell.w6.search_view.replace.replacement.clone();
    let is_open_only = matches!(
        state.shell.w6.search_view.scope.kind,
        kode_core::search::SearchScopeKind::OpenOnly
    );
    let query_text = state.shell.search_query.clone();
    let case_sensitive = state.shell.search_case_sensitive;
    let (report, actions, untitled_stats) = {
        let mut c = super::reduce::controller_mut(state)?;
        let untitled = if is_open_only {
            c.replace_open_untitled_buffers(&query_text, &replacement, case_sensitive)
        } else {
            (0, 0)
        };
        let (report, actions) = c.execute_confirmed_global_replace_actions(&snapshots, &replacement);
        let _ = c.refresh_workspace();
        c.invalidate_quick_open_index();
        (report, actions, untitled)
    };
    let reloaded = actions
        .iter()
        .filter(|a| matches!(a, kode_core::search::ReplaceReloadAction::ReloadedClean(_)))
        .count();
    let conflicts = actions
        .iter()
        .filter(|a| {
            matches!(
                a,
                kode_core::search::ReplaceReloadAction::ConflictDirtyBuffer { .. }
            )
        })
        .count();
    let summary = tr_args(
        "dialog-replace-all-summary",
        &[
            ("files", ArgValue::Int(report.replaced_files.saturating_add(untitled_stats.0) as i64)),
            ("hits", ArgValue::Int(report.replaced_matches.saturating_add(untitled_stats.1) as i64)),
            ("reloaded", ArgValue::Int(reloaded as i64)),
            ("conflicts", ArgValue::Int(conflicts as i64)),
            ("skipped", ArgValue::Int(report.skipped.len() as i64)),
            ("failed", ArgValue::Int(report.failed.len() as i64)),
        ],
    );
    state.shell.w6.search_view.record_reload_actions(actions);
    state.shell.w6.search_view.replace.record_report(report);
    state.shell.notice = Some(summary);
    Ok(())
}
