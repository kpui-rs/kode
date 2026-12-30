// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard navigation, syntax-highlighted preview sync, and `SingleLineInput` routing
//! for the floating Find/Replace in Files modal and sidebar search aux inputs.

use kpui::platform::PlatformCommand;

use crate::search_panel::modal_state::{
    ControllerValidationSnapshot, MatchDirection, SearchModalField,
};
use crate::search_panel::single_line_input::SingleLineOutcome;
use crate::workbench_app::input::{MOD_ALT, MOD_SHIFT, VK_RETURN, filter};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const MOD_CONTROL: u16 = 2;
const VK_ESCAPE: u32 = 0x1B;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_TAB: u32 = 0x09;
const VK_DELETE: u32 = 0x2E;
const VK_F3: u32 = 0x72;

/// Handles `Up`/`Down`/`Enter`/`Ctrl+Enter`/`Tab`/`Escape` inside Find/Replace in Files.
pub(crate) fn handle_find_in_files_modal_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    match virtual_key {
        VK_ESCAPE => {
            let modal = &mut state.shell.w6.search_view.modal;
            if modal.file_mask_menu_open || modal.filter_menu_open {
                modal.file_mask_menu_open = false;
                modal.filter_menu_open = false;
                return Some(true);
            }
            None
        }
        VK_DOWN | VK_UP => {
            let forward = virtual_key == VK_DOWN;
            let hit_count = visible_modal_hit_count(state);
            let on_query = state.shell.w6.search_view.modal.focused_field == SearchModalField::Query;
            let cycle_history = on_query && ((modifiers & MOD_ALT != 0) || hit_count == 0);
            if cycle_history {
                let _ = cycle_query_history(state, !forward);
                return Some(true);
            }
            let delta = if forward { 1 } else { -1 };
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
        VK_RETURN => Some(handle_modal_return(state, modifiers)),
        VK_F3 => {
            let _ = step_search_dock_match(state, modifiers & MOD_SHIFT == 0);
            Some(true)
        }
        _ => handle_modal_query_key(state, virtual_key, modifiers),
    }
}

/// Handles `Enter` (open selected match) and `Ctrl+Enter` (Open in Find Window / New Tab).
fn handle_modal_return(state: &mut WorkbenchState, modifiers: u16) -> bool {
    state
        .shell
        .w6
        .search_view
        .modal
        .history
        .push(&state.shell.search_query);
    if modifiers & MOD_CONTROL != 0 {
        use crate::workbench_app::emit::overlays::find_in_files_dialog::actions::{
            FindModalAction, apply_find_modal_action,
        };
        apply_find_modal_action(state, FindModalAction::OpenInFindWindow);
        return true;
    }
    let selected = state.shell.w6.search_view.modal.selected_index;
    if let Some(hit) = visible_modal_hit_at(state, selected) {
        state.shell.w6.find_in_files_open = false;
        state.shell.active_input = ActiveInput::Editor;
        let _ = state.controller.try_borrow_mut().map(|mut c| {
            if c.open_search_hit(&hit.path).is_ok() {
                c.jump_to_line_col(hit.line.saturating_sub(1), hit.column.saturating_sub(1));
            }
        });
    }
    true
}

/// Returns the non-dismissed hit count using the shared `SearchPanelViewState::visible_hits` SSOT.
fn visible_modal_hit_count(state: &WorkbenchState) -> usize {
    let view_state = &state.shell.w6.search_view;
    state
        .controller
        .try_borrow()
        .map_or(0, |c| view_state.visible_hit_count(c.all_search_hits()))
}

/// Returns the clamped non-dismissed hit at `index` using the shared SSOT.
fn visible_modal_hit_at(
    state: &WorkbenchState,
    index: usize,
) -> Option<kode_core::search::SearchHit> {
    let view_state = &state.shell.w6.search_view;
    state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| view_state.visible_hit_at(c.all_search_hits(), index).map(|(h, _)| h.clone()))
}

/// Steps Search query history backward (`older = true`) or forward (`older = false`).
pub(crate) fn cycle_query_history(state: &mut WorkbenchState, older: bool) -> bool {
    let modal = &mut state.shell.w6.search_view.modal;
    let next = if older {
        modal.history.step_prev(&state.shell.search_query)
    } else {
        modal.history.step_next()
    };
    let Some(query) = next else {
        return false;
    };
    state.shell.search_query = query;
    modal.query_input.sync_from_external(&state.shell.search_query);
    modal.selected_index = 0;
    filter::restart_search(state);
    true
}

/// Steps forward (`F3`) or backward (`Shift+F3`) through visible Search dock matches.
pub(crate) fn step_search_dock_match(state: &mut WorkbenchState, forward: bool) -> bool {
    let hit_count = visible_modal_hit_count(state);
    if hit_count == 0 {
        return false;
    }
    let current = state.shell.w6.search_view.modal.selected_index % hit_count;
    let next = if forward {
        (current + 1) % hit_count
    } else {
        (current + hit_count - 1) % hit_count
    };
    state.shell.w6.search_view.modal.selected_index = next;
    let Some(hit) = visible_modal_hit_at(state, next) else {
        return false;
    };
    sync_modal_preview_context(state);
    let _ = state.controller.try_borrow_mut().map(|mut c| {
        if c.open_search_hit(&hit.path).is_ok() {
            c.jump_to_line_col(hit.line.saturating_sub(1), hit.column.saturating_sub(1));
        }
    });
    true
}

/// Dismisses the currently selected visible search hit using the shared Wave 26 SSOT.
pub(crate) fn dismiss_selected_search_hit(state: &mut WorkbenchState) -> bool {
    let selected = state.shell.w6.search_view.modal.selected_index;
    let Some(hit) = visible_modal_hit_at(state, selected) else {
        return false;
    };
    state
        .shell
        .w6
        .search_view
        .dismiss_hit(&hit.path, hit.line, hit.column);
    let remaining = visible_modal_hit_count(state);
    state.shell.w6.search_view.modal.selected_index = if remaining == 0 {
        0
    } else {
        selected.min(remaining - 1)
    };
    sync_modal_preview_context(state);
    true
}

/// Dispatches Search dock `F3`/`Shift+F3` stepping, `Delete` hit dismiss, history, and aux keys.
pub(crate) fn handle_search_dock_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    if virtual_key == VK_F3 {
        return Some(step_search_dock_match(state, modifiers & MOD_SHIFT == 0));
    }
    if state.shell.active_input == ActiveInput::Search
        && virtual_key == VK_DELETE
        && modifiers & (MOD_CONTROL | MOD_ALT) == 0
        && (modifiers & MOD_SHIFT != 0 || state.shell.search_query.is_empty())
    {
        return Some(dismiss_selected_search_hit(state));
    }
    if state.shell.active_input == ActiveInput::Search && matches!(virtual_key, VK_UP | VK_DOWN) {
        let older = virtual_key == VK_UP;
        return Some(cycle_query_history(state, older));
    }
    handle_search_aux_key(state, virtual_key, modifiers)
}

/// Routes character text directly into the active Find in Files modal input buffer.
pub(crate) fn handle_find_in_files_modal_text(state: &mut WorkbenchState, text: &str) -> bool {
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    if state.shell.w6.search_view.modal.focused_field != SearchModalField::Query {
        return super::handle_w8_text(state, text).unwrap_or(false);
    }
    let modal = &mut state.shell.w6.search_view.modal;
    modal.query_input.sync_from_external(&state.shell.search_query);
    if !modal.query_input.insert_text(&filtered) {
        return false;
    }
    state.shell.search_query = modal.query_input.text().to_owned();
    modal.selected_index = 0;
    modal.history.reset_cursor();
    filter::restart_search(state);
    true
}

/// Routes editing, navigation, and clipboard chords into the modal Query `SingleLineInput`.
fn handle_modal_query_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    if state.shell.w6.search_view.modal.focused_field != SearchModalField::Query {
        return None;
    }
    let modal = &mut state.shell.w6.search_view.modal;
    modal.query_input.sync_from_external(&state.shell.search_query);
    match modal.query_input.handle_key(virtual_key, modifiers) {
        SingleLineOutcome::Ignored => None,
        SingleLineOutcome::Moved | SingleLineOutcome::Cancel | SingleLineOutcome::Submit => {
            Some(true)
        }
        SingleLineOutcome::Changed => {
            state.shell.search_query = modal.query_input.text().to_owned();
            modal.selected_index = 0;
            modal.history.reset_cursor();
            filter::restart_search(state);
            Some(true)
        }
        SingleLineOutcome::Copy(text) => {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            Some(true)
        }
        SingleLineOutcome::Cut(text) => {
            state.shell.search_query = modal.query_input.text().to_owned();
            modal.selected_index = 0;
            modal.history.reset_cursor();
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            filter::restart_search(state);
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

/// Applies the active modal scope (`Project` / `Directory` / `OpenFiles` / `CurrentFile`) globs.
///
/// Guards against silent widening to the entire project when `Directory` or `CurrentFile` is
/// selected without an active file, or when `OpenFiles` has no file-backed open tabs.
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
    let mut excludes = query.exclude_globs.clone();
    let block_all = |inc: &mut Vec<String>, exc: &mut Vec<String>| {
        inc.push(crate::workbench_app::emit::project::search::scope::NO_ACTIVE_FILE_SCOPE_GLOB.to_owned());
        exc.push("**".to_owned());
    };
    match scope {
        FindModalScope::Project => {}
        FindModalScope::CurrentFile => {
            let rel = c.active_relative_path().replace('\\', "/");
            if rel.is_empty() {
                block_all(&mut includes, &mut excludes);
            } else {
                includes.push(rel);
            }
        }
        FindModalScope::Directory => {
            let rel = c.active_relative_path().replace('\\', "/");
            if rel.is_empty() {
                block_all(&mut includes, &mut excludes);
            } else if let Some((dir, _)) = rel.rsplit_once('/') {
                includes.push(format!("{dir}/**"));
            }
        }
        FindModalScope::OpenFiles => {
            let open_paths = c.open_file_relative_paths();
            if open_paths.is_empty() {
                // Keep includes empty so open untitled buffers remain searchable while disk files stay excluded.
                excludes.push("**".to_owned());
            } else {
                includes.extend(open_paths);
            }
        }
    }
    query = query
        .with_include_globs(includes)
        .with_exclude_globs(excludes);
    query
}

/// Refreshes the cached syntax-highlighted preview context for the selected visible modal hit.
pub(crate) fn sync_modal_preview_context(state: &mut WorkbenchState) {
    let selected = state.shell.w6.search_view.modal.selected_index;
    let ctx = state.controller.try_borrow().ok().and_then(|c| {
        let (hit, clamped) = state
            .shell
            .w6
            .search_view
            .visible_hit_at(c.all_search_hits(), selected)?;
        let _ = clamped;
        c.load_search_preview_context(&hit.path, hit.line, 4, &hit.matched_text)
    });
    state.shell.w6.search_view.modal.preview_context = ctx;
}

/// Mirrors controller validation state, syncs `modal.scope` -> `scope.kind`, and refreshes preview.
pub(crate) fn sync_validation_and_preview(state: &mut WorkbenchState) {
    if let Ok(controller) = state.controller.try_borrow() {
        let active_rel = controller.active_relative_path();
        let active_opt = (!active_rel.is_empty()).then_some(active_rel.as_str());
        let _ = crate::workbench_app::emit::project::search::scope::sync_modal_scope_to_kind(
            &mut state.shell.w6.search_view,
            active_opt,
        );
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
    let _ = filter::sync_search_refresh_state(state);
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

#[cfg(test)]
#[path = "search_modal_tests.rs"]
mod tests;
