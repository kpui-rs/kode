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
        _ => handle_modal_query_key(state, virtual_key, modifiers),
    }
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

/// Refreshes the cached syntax-highlighted preview context for the selected modal hit.
pub(crate) fn sync_modal_preview_context(state: &mut WorkbenchState) {
    let selected = state.shell.w6.search_view.modal.selected_index;
    let ctx = state.controller.try_borrow().ok().and_then(|c| {
        let hit = c.all_search_hits().get(selected)?;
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
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use kpui::platform::PlatformEvent;
    use kpui::types::WindowId;

    use crate::search_panel::modal_state::SearchModalField;
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::input::routing::handle_platform_input;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};

    fn wait_for_search(state: &mut WorkbenchState) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                let _ = c.poll_async_services();
                if c.search_hit_count() > 0 {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn ctrl_shift_f_keeps_left_dock_and_routes_query_typing_backspace_and_enter() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-w9-find-{}-{nonce}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("alpha.rs"), "pub fn alpha_finder() {}\n").unwrap();

        let controller = Rc::new(RefCell::new(KodeWorkbench::new(&dir).unwrap()));
        let mut state = WorkbenchState::new(controller, WindowId::INVALID);
        state.shell.left.open = true;
        state.shell.left.active = PanelId::Project;

        // Open Find in Files via Ctrl+Shift+F (left dock must remain on Project).
        handle_platform_input(
            &mut state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x46,
                pressed: true,
                modifiers: 0x0003,
            },
        );
        assert!(state.shell.w6.find_in_files_open);
        assert!(!state.shell.w6.find_in_files_replace);
        assert!(state.shell.left.open);
        assert_eq!(state.shell.left.active, PanelId::Project);
        assert_eq!(
            state.shell.w6.search_view.modal.focused_field,
            SearchModalField::Query
        );

        // Typing immediately enters the modal query buffer and finds matches.
        handle_platform_input(
            &mut state,
            &PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "alpha_finder".to_owned(),
                from_ime: false,
            },
        );
        assert_eq!(state.shell.search_query, "alpha_finder");
        assert_eq!(state.shell.w6.search_view.modal.query_input.text(), "alpha_finder");
        wait_for_search(&mut state);
        assert!(
            state.controller.borrow().search_hit_count() >= 1,
            "expected live search match for alpha_finder"
        );

        // Backspace edits the modal query buffer even with the left Search dock closed.
        handle_platform_input(
            &mut state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x08,
                pressed: true,
                modifiers: 0,
            },
        );
        assert_eq!(state.shell.search_query, "alpha_finde");
        assert_eq!(state.shell.w6.search_view.modal.query_input.text(), "alpha_finde");
        wait_for_search(&mut state);
        assert!(state.controller.borrow().search_hit_count() >= 1);

        // Command::SearchFocusQuery round-trips cleanly without colliding with FocusSearch.
        let focus_cmd = crate::workbench_app::messages::Command::SearchFocusQuery;
        assert_eq!(
            crate::workbench_app::messages::Command::decode(focus_cmd.raw()),
            WorkbenchMsg::SearchFocusQuery
        );
        assert_eq!(state.shell.left.active, PanelId::Project);

        // Pressing Enter opens the matched file at line 1 and closes the modal.
        handle_platform_input(
            &mut state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x0D,
                pressed: true,
                modifiers: 0,
            },
        );
        assert!(!state.shell.w6.find_in_files_open);
        assert_eq!(state.shell.active_input, ActiveInput::Editor);
        assert_eq!(state.controller.borrow().active_relative_path(), "alpha.rs");
        assert_eq!(state.controller.borrow().cursor_line_1based(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
