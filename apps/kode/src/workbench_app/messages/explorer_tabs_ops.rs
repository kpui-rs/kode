// @author kongweiguang
#![deny(unsafe_code)]

//! Live reducer handlers for Explorer ops (`F2` rename, Trash confirm, Cut/Copy/Paste)
//! and grouped Search / safe Global Replace.

use kode_core::i18n::ArgValue;

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::ActiveInput;

/// Records both legacy `shell.notice` and a structured Toast with explicit severity without duplicates.
fn set_typed_notice(
    state: &mut WorkbenchState,
    severity: ToastSeverity,
    text: String,
    source: &'static str,
) {
    state.shell.notifications.push_bridged_notice(
        severity,
        &text,
        source,
        super::feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(text);
}

/// Handles Explorer rename/trash/clipboard and Search/Replace commands.
pub(super) fn try_reduce_w8_ops(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<Option<WorkbenchMsg>, String> {
    match message {
        WorkbenchMsg::ExplorerMenuAction(raw) if super::palette_edit_ops::try_handle_explorer_file_history(state, raw) => Ok(None),
        WorkbenchMsg::ExplorerMenuAction(action_raw) => {
            super::explorer_drag::reduce_explorer_action(state, action_raw)?;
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
            crate::workbench_app::emit::project::explorer::set_trash_batch_mirror(Vec::new());
            let _ = super::reduce::with_controller(state, |c| {
                c.explorer_ops_mut().clear_pending_trash_batch();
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
            handle_search_dismiss_or_modal_action(state, loc_id);
            Ok(None)
        }
        WorkbenchMsg::SearchDismissFile(path_id) => {
            dismiss_search_file(state, path_id);
            Ok(None)
        }
        WorkbenchMsg::SearchReplaceCurrent(loc_id) => { replace_single_search_hit(state, loc_id)?; Ok(None) }
        WorkbenchMsg::SearchReplaceFile(path_id) => { replace_search_file(state, path_id)?; Ok(None) }
        WorkbenchMsg::SearchReplaceAll => {
            prepare_global_replace(state)?;
            Ok(None)
        }
        WorkbenchMsg::SearchOpenInEditorTab => {
            let query = state.shell.search_query.clone();
            match state.controller.try_borrow_mut().map_err(|_| "controller busy".to_string()).and_then(|mut c| c.open_search_results_in_editor_tab(&query)) {
                Ok(()) => { state.shell.w6.find_in_files_open = false; state.shell.active_input = ActiveInput::Editor; }
                Err(err) => set_typed_notice(state, ToastSeverity::Error, err, "Search"),
            }
            Ok(None)
        }
        WorkbenchMsg::SearchSetScope(100) => { state.shell.w6.find_replace.preserve_case = !state.shell.w6.find_replace.preserve_case; Ok(None) }
        WorkbenchMsg::SearchSetScope(101) => { if state.shell.w6.find_replace.replace_open { state.shell.w6.find_replace.focus_replace = true; state.shell.active_input = ActiveInput::EditorFind; } Ok(None) }
        WorkbenchMsg::SearchSetScope(idx) => {
            if let Some(scope) = crate::search_panel::modal_state::FindModalScope::ALL.get(idx as usize).copied() {
                state.shell.w6.search_view.modal.scope = scope;
                crate::workbench_app::input::restart_search(state);
            }
            Ok(None)
        }
        WorkbenchMsg::SearchTogglePreserveCase | WorkbenchMsg::SearchToggleIncludeIgnored => { toggle_search_flag(state, message); Ok(None) }
        WorkbenchMsg::SearchConfirmReplaceAll => { execute_confirmed_global_replace(state)?; Ok(None) }
        WorkbenchMsg::SearchCancelReplaceAll => {
            state.shell.w6.pending_replace_snapshots.clear();
            state.shell.w6.search_view.replace.cancel_confirm();
            Ok(None)
        }
        other => Ok(Some(other)),
    }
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

/// Executes the confirmed OS Recycle Bin move across single or batched selections.
pub(crate) fn confirm_explorer_trash(state: &mut WorkbenchState) -> Result<(), String> {
    use crate::workbench_app::controller::explorer_ops::ExplorerBatchTrashOutcome;
    use crate::workbench_app::emit::statusbar::pickers::PermanentDeleteConfirmState;
    let _ = state.shell.w6.explorer_trash_confirm.take();
    crate::workbench_app::emit::project::explorer::set_trash_batch_mirror(Vec::new());
    let (expected_gen, outcome) = {
        let mut c = super::reduce::controller_mut(state)?;
        let expected_gen = c.workspace_gen();
        (expected_gen, c.attempt_explorer_trash_batch(expected_gen))
    };
    match outcome {
        ExplorerBatchTrashOutcome::Trashed(paths) => {
            let notice = match paths.as_slice() {
                [only] => Some(tr_args("dialog-explorer-trashed", &[("path", ArgValue::Str(only))])),
                many if !many.is_empty() => Some(tr_args("explorer-trashed-batch", &[("count", ArgValue::Int(many.len() as i64))])),
                _ => None,
            };
            if let Some(text) = notice {
                set_typed_notice(state, ToastSeverity::Success, text, "Explorer");
            } else {
                state.shell.notice = None;
            }
            Ok(())
        }
        ExplorerBatchTrashOutcome::Unavailable { path, is_dir, remaining, .. } => {
            state.shell.statusbar_picker.permanent_delete_confirm = Some(PermanentDeleteConfirmState {
                path, is_dir, expected_gen, focused_cancel: true,
            });
            let text = if remaining > 0 {
                tr_args("explorer-permanent-delete-skipped", &[("remaining", ArgValue::Int(remaining as i64))])
            } else {
                tr("explorer-permanent-delete-unavailable")
            };
            set_typed_notice(state, ToastSeverity::Warning, text, "Explorer");
            Ok(())
        }
        ExplorerBatchTrashOutcome::Failed { error, .. } => Err(error),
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
        let (severity, text) = if issues.is_empty() {
            (ToastSeverity::Info, tr("dialog-replace-no-matches"))
        } else {
            (
                ToastSeverity::Warning,
                tr_args(
                    "dialog-replace-prepare-skipped",
                    &[("count", ArgValue::Int(issues.len() as i64))],
                ),
            )
        };
        set_typed_notice(state, severity, text, "Search");
        return Ok(());
    }
    let template = active_replacement_template(state);
    let preview = crate::search_panel::replace::preview::build_replace_preview_with_template(
        &snapshots, &template,
    );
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

/// Routes high-bit tagged modal actions through the modal handler, else dismisses one hit.
fn handle_search_dismiss_or_modal_action(state: &mut WorkbenchState, loc_id: u64) {
    use crate::workbench_app::emit::overlays::find_in_files_dialog::actions::{
        FindModalAction, apply_find_modal_action,
    };
    if let Some(action) = FindModalAction::decode(loc_id) {
        apply_find_modal_action(state, action);
    } else {
        dismiss_search_hit(state, loc_id);
    }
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

/// Replaces all non-dismissed matches in one file atomically and updates visible hits.
fn replace_search_file(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    let Some(path) = state.paths.try_borrow().ok().and_then(|p| p.get(path_id).map(str::to_owned)) else { return Ok(()); };
    let sv = &state.shell.w6.search_view;
    if sv.is_file_dismissed(&path) || (state.shell.search_regex && sv.modal.regex_error.is_some()) { return Ok(()); }
    let (template, dismissed) = (active_replacement_template(state), sv.dismissed_hits.clone());
    let (report, actions, replaced) = {
        let mut c = super::reduce::controller_mut(state)?;
        let out = c.replace_file_hits_with_template(&path, &dismissed, &template)?;
        let _ = c.refresh_workspace(); c.invalidate_quick_open_index(); out
    };
    for (p, l, col) in replaced { state.shell.w6.search_view.dismiss_hit(&p, l, col); }
    let (sev, msg) = crate::workbench_app::controller::KodeWorkbench::classify_replace_file_notice(&report, &actions);
    state.shell.w6.search_view.record_reload_actions(actions); state.shell.w6.search_view.replace.record_report(report);
    set_typed_notice(state, sev, msg, "Search"); Ok(())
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
    let template = active_replacement_template(state);
    let action = {
        let mut c = super::reduce::controller_mut(state)?;
        let action = c.replace_single_hit_with_template(
            &target.path,
            target.line,
            target.col,
            &template,
        )?;
        let _ = c.refresh_workspace();
        c.invalidate_quick_open_index();
        action
    };
    match &action {
        kode_core::search::ReplaceReloadAction::ReloadedClean(path) => {
            state.shell.w6.search_view.dismiss_hit(path, target.line, target.col);
            let msg = tr_args("dialog-replace-one-done", &[("path", ArgValue::Str(path))]);
            set_typed_notice(state, ToastSeverity::Success, msg, "Search");
        }
        kode_core::search::ReplaceReloadAction::ConflictDirtyBuffer { path, .. } => {
            let msg = tr_args("dialog-replace-dirty-conflict", &[("path", ArgValue::Str(path))]);
            set_typed_notice(state, ToastSeverity::Warning, msg, "Search");
        }
        kode_core::search::ReplaceReloadAction::SkippedExternalModified(path) => {
            let msg = tr_args("dialog-replace-external-skipped", &[("path", ArgValue::Str(path))]);
            set_typed_notice(state, ToastSeverity::Warning, msg, "Search");
        }
        kode_core::search::ReplaceReloadAction::Failed { path, reason } => {
            let msg = tr_args(
                "dialog-replace-failed",
                &[("path", ArgValue::Str(path)), ("reason", ArgValue::Str(reason))],
            );
            set_typed_notice(state, ToastSeverity::Error, msg, "Search");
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
    let template = active_replacement_template(state);
    let is_open_only = matches!(
        state.shell.w6.search_view.scope.kind,
        kode_core::search::SearchScopeKind::OpenOnly
    );
    state
        .shell
        .w6
        .search_view
        .modal
        .history
        .push(&state.shell.search_query);
    let (report, actions, untitled_stats) = {
        let mut c = super::reduce::controller_mut(state)?;
        let untitled = if is_open_only {
            c.replace_open_untitled_buffers_with_template(&template)
        } else {
            (0, 0)
        };
        let (report, actions) =
            c.execute_confirmed_global_replace_actions_with_template(&snapshots, &template);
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
    let files = report.replaced_files.saturating_add(untitled_stats.0);
    let hits = report.replaced_matches.saturating_add(untitled_stats.1);
    let (severity, summary) = if report.failed.is_empty() && conflicts == 0 && report.skipped.is_empty() {
        (
            ToastSeverity::Success,
            tr_args(
                "search-summary-clean",
                &[("files", ArgValue::Int(files as i64)), ("hits", ArgValue::Int(hits as i64))],
            ),
        )
    } else {
        let severity = if !report.failed.is_empty() {
            ToastSeverity::Error
        } else {
            ToastSeverity::Warning
        };
        let text = tr_args(
            "dialog-replace-all-summary",
            &[
                ("files", ArgValue::Int(files as i64)),
                ("hits", ArgValue::Int(hits as i64)),
                ("reloaded", ArgValue::Int(reloaded as i64)),
                ("conflicts", ArgValue::Int(conflicts as i64)),
                ("skipped", ArgValue::Int(report.skipped.len() as i64)),
                ("failed", ArgValue::Int(report.failed.len() as i64)),
            ],
        );
        (severity, text)
    };
    state.shell.w6.search_view.record_reload_actions(actions);
    state.shell.w6.search_view.replace.record_report(report);
    set_typed_notice(state, severity, summary, "Search");
    Ok(())
}

/// Builds the active `ReplacementTemplate` from live shell query flags and search view state.
fn active_replacement_template(
    state: &WorkbenchState,
) -> crate::search_panel::replace::ReplacementTemplate {
    state.shell.w6.search_view.replacement_template(
        &state.shell.search_query,
        crate::search_panel::replace::preview::ReplacePreviewOptions {
            case_sensitive: state.shell.search_case_sensitive,
            is_regex: state.shell.search_regex,
            preserve_case: state.shell.w6.search_view.replace.preserve_case,
        },
    )
}

/// Toggles `preserve_case` or `include_ignored` and restarts search when ignore rules change.
fn toggle_search_flag(state: &mut WorkbenchState, message: WorkbenchMsg) {
    match message {
        WorkbenchMsg::SearchTogglePreserveCase => {
            state.shell.w6.search_view.replace.preserve_case =
                !state.shell.w6.search_view.replace.preserve_case;
        }
        WorkbenchMsg::SearchToggleIncludeIgnored => {
            state.shell.w6.search_view.scope.include_ignored =
                !state.shell.w6.search_view.scope.include_ignored;
            crate::workbench_app::input::restart_search(state);
        }
        _ => {}
    }
}
