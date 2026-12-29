// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard navigation, syntax-highlighted preview sync, and `SingleLineInput` routing
//! for the floating Find/Replace in Files modal and sidebar search aux inputs.

use kpui::platform::PlatformCommand;

use crate::search_panel::modal_state::{
    ControllerValidationSnapshot, MatchDirection, SearchModalField,
};
use crate::search_panel::single_line_input::SingleLineOutcome;
use crate::workbench_app::input::{MOD_SHIFT, VK_RETURN, filter};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_TAB: u32 = 0x09;

/// Handles `Up`/`Down`/`Enter`/`Tab` navigation inside the floating Find/Replace in Files modal.
pub(crate) fn handle_find_in_files_modal_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    match virtual_key {
        VK_DOWN | VK_UP => {
            let delta = if virtual_key == VK_DOWN { 1 } else { -1 };
            let hit_count = state
                .controller
                .try_borrow()
                .map_or(0, |c| c.search_hit_count());
            state
                .shell
                .w6
                .search_view
                .modal
                .move_selection(delta, hit_count, 8);
            sync_modal_preview_context(state);
            Some(true)
        }
        VK_TAB => {
            let direction = if modifiers & MOD_SHIFT != 0 {
                MatchDirection::Backward
            } else {
                MatchDirection::Forward
            };
            let replace_mode = state.shell.w6.find_in_files_replace;
            state
                .shell
                .w6
                .search_view
                .modal
                .cycle_field(replace_mode, direction);
            state.shell.active_input = match state.shell.w6.search_view.modal.focused_field {
                SearchModalField::Query => ActiveInput::Search,
                SearchModalField::Include => ActiveInput::SearchInclude,
                SearchModalField::Exclude => ActiveInput::SearchExclude,
                SearchModalField::Replace => ActiveInput::SearchReplace,
            };
            Some(true)
        }
        VK_RETURN => {
            let selected = state.shell.w6.search_view.modal.selected_index;
            let target = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.all_search_hits().get(selected).cloned());
            if let Some(hit) = target {
                state.shell.w6.find_in_files_open = false;
                state.shell.active_input = ActiveInput::Editor;
                let _ = state.controller.try_borrow_mut().map(|mut c| {
                    if c.open_search_hit(&hit.path).is_ok() {
                        c.jump_to_line_col(hit.line.saturating_sub(1), hit.column.saturating_sub(1));
                    }
                });
            }
            Some(true)
        }
        _ => None,
    }
}

/// Applies the active modal scope (`Project` / `Directory` / `OpenFiles` / `CurrentFile`) globs.
pub(crate) fn apply_modal_scope_filter(
    state: &WorkbenchState,
    mut query: kode_core::search::SearchQuery,
) -> kode_core::search::SearchQuery {
    use crate::search_panel::modal_state::FindModalScope;
    let scope = state.shell.w6.search_view.modal.scope;
    if scope == FindModalScope::Project {
        return query;
    }
    let Ok(c) = state.controller.try_borrow() else {
        return query;
    };
    let mut includes = query.include_globs.clone();
    match scope {
        FindModalScope::Project => {}
        FindModalScope::CurrentFile => {
            let rel = c.active_relative_path();
            if !rel.is_empty() {
                includes.push(rel);
            }
        }
        FindModalScope::Directory => {
            let rel = c.active_relative_path();
            if let Some((dir, _)) = rel.rsplit_once('/') {
                includes.push(format!("{dir}/**"));
            }
        }
        FindModalScope::OpenFiles => {
            includes.extend(c.open_file_relative_paths());
        }
    }
    query = query.with_include_globs(includes);
    query
}

/// Refreshes the cached syntax-highlighted preview context for the selected modal hit.
pub(crate) fn sync_modal_preview_context(state: &mut WorkbenchState) {
    let selected = state.shell.w6.search_view.modal.selected_index;
    let ctx = state.controller.try_borrow().ok().and_then(|c| {
        let hit = c.all_search_hits().get(selected)?;
        c.load_search_preview_context(&hit.path, hit.line, 4, &hit.matched_text)
    });
    state.shell.w6.search_view.modal.preview_context = ctx;
}

/// Mirrors controller validation state and refreshes preview context after search restarts.
pub(crate) fn sync_validation_and_preview(state: &mut WorkbenchState) {
    if let Ok(controller) = state.controller.try_borrow() {
        let (rx_err, stale, repl_ok) = controller.search_validation_state();
        state
            .shell
            .w6
            .search_view
            .modal
            .sync_controller_validation(ControllerValidationSnapshot {
                regex_error: rx_err,
                results_stale: stale,
                replace_enabled: repl_ok,
            });
    }
    sync_modal_preview_context(state);
}

/// Routes full cursor, selection, copy/cut/paste, and backspace/delete keys into search aux inputs.
pub(crate) fn handle_search_aux_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    state.shell.w6.search_view.sync_specs_to_inputs();
    let (input, is_filter) = match state.shell.active_input {
        ActiveInput::SearchInclude => (&mut state.shell.w6.search_view.modal.include_input, true),
        ActiveInput::SearchExclude => (&mut state.shell.w6.search_view.modal.exclude_input, true),
        ActiveInput::SearchReplace => (&mut state.shell.w6.search_view.modal.replace_input, false),
        _ => return None,
    };
    match input.handle_key(virtual_key, modifiers) {
        SingleLineOutcome::Ignored => None,
        SingleLineOutcome::Moved | SingleLineOutcome::Cancel => Some(true),
        SingleLineOutcome::Submit => {
            if is_filter {
                filter::restart_search(state);
            }
            Some(true)
        }
        SingleLineOutcome::Changed => {
            state.shell.w6.search_view.sync_inputs_to_specs();
            if is_filter {
                filter::restart_search(state);
            }
            Some(true)
        }
        SingleLineOutcome::Copy(text) => {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            Some(true)
        }
        SingleLineOutcome::Cut(text) => {
            state.shell.w6.search_view.sync_inputs_to_specs();
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            if is_filter {
                filter::restart_search(state);
            }
            Some(true)
        }
        SingleLineOutcome::PasteRequested => {
            if state.window_id.is_defined() {
                state
                    .pending_commands
                    .push(PlatformCommand::RequestClipboardText {
                        window: state.window_id,
                    });
            }
            Some(true)
        }
    }
}
