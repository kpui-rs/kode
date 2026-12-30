// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 8 event bridge for Quick Open shortcuts/modal, `FolderDialogResult`, and `HostActionError`.

#[path = "search_modal.rs"]
pub(super) mod search_modal;

use kode_core::i18n::ArgValue;
use kpui::platform::PlatformEvent;

use super::quick_open::{
    QuickOpenInputOutcome, handle_quick_open_key, handle_quick_open_text, match_quick_open_shortcut,
};
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::search_quick_open::{
    apply_quick_open_accept, open_quick_open, sync_quick_open_after_workspace_switch,
};

/// Handles Wave 8 platform events before standard routing, returning `Some(rebuild)` when consumed.
#[allow(
    clippy::too_many_lines,
    reason = "Flat exhaustive routing for Wave 8 folder dialog, host errors, and Quick Open"
)]
pub(super) fn try_handle_w8_event(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> Option<bool> {
    if let Some(handled) = super::overlay_dispatch::try_handle_topmost_overlay(state, event) {
        return Some(handled);
    }
    match event {
        PlatformEvent::FolderDialogResult {
            window,
            request_id,
            path,
        } => {
            if *window != state.window_id || *request_id != state.shell.w6.folder_dialog_req_id {
                return Some(false);
            }
            state.shell.w6.folder_dialog_req_id = 0;
            let Some(folder) = path else {
                return Some(false);
            };
            let result = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_string())
                .and_then(|mut c| {
                    c.switch_workspace_root(std::path::Path::new(folder))?;
                    Ok((c.workspace_gen(), c.workspace_title()))
                });
            match result {
                Ok((ws_gen, title)) => {
                    sync_quick_open_after_workspace_switch(state, ws_gen, &title);
                }
                Err(err) => {
                    state.shell.notice = Some(err);
                }
            }
            Some(true)
        }
        PlatformEvent::HostActionError {
            window,
            action,
            reason,
        } => {
            if *window == state.window_id {
                state.shell.notice = Some(tr_args(
                    "dialog-host-action-failed",
                    &[
                        ("action", ArgValue::Str(action)),
                        ("reason", ArgValue::Str(reason)),
                    ],
                ));
                return Some(true);
            }
            Some(false)
        }
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            modifiers,
            ..
        } => handle_w8_key(state, *virtual_key, *modifiers),
        PlatformEvent::TextInput { text, .. } => handle_w8_text(state, text),
        PlatformEvent::WakeRequested | PlatformEvent::IdleTimeout => {
            if let Ok(mut c) = state.controller.try_borrow_mut()
                && let Some(snapshot) = c.poll_quick_open_index()
            {
                let applied = state.shell.w6.quick_open.apply_index_snapshot(snapshot);
                if applied && state.shell.w6.quick_open.open {
                    return Some(true);
                }
                return None;
            }
            None
        }
        _ => None,
    }
}

/// Dismisses only the single topmost active modal, prompt, popup, or Settings overlay.
pub(crate) fn dismiss_overlays(state: &mut WorkbenchState) -> bool {
    if let Some(overlay) = super::overlay_dispatch::resolve_topmost(state) {
        return super::overlay_dispatch::dismiss_overlay(state, overlay);
    }
    let had_hover = state.shell.w6.explorer_drag_hover.take().is_some();
    let had_drag = state
        .controller
        .try_borrow_mut()
        .is_ok_and(|mut controller| {
            let active = controller.explorer_ops().drag_is_active();
            if active {
                controller.explorer_ops_mut().cancel_drag();
            }
            active
        });
    had_hover || had_drag
}

/// Routes keyboard events for Explorer rename/trash dialogs, Quick Open, and Search inputs.
fn handle_w8_key(state: &mut WorkbenchState, virtual_key: u32, modifiers: u16) -> Option<bool> {
    if state.shell.w6.floating_picker.recorder.active {
        return Some(handle_key_recorder_key(state, virtual_key, modifiers));
    }
    if state.shell.settings_open {
        return None;
    }
    if state.shell.w6.explorer_rename_prompt.is_some() {
        return super::explorer_view::handle_inline_name_key(state, virtual_key, modifiers)
            .or_else(|| Some(handle_rename_key(state, virtual_key)));
    }
    if state.shell.statusbar_picker.permanent_delete_confirm.is_some() {
        return Some(handle_permanent_delete_key(state, virtual_key));
    }
    if state.shell.w6.explorer_trash_confirm.is_some() {
        return Some(handle_trash_key(state, virtual_key));
    }
    if state.shell.w6.recent_files.open {
        return Some(super::recent_files::handle_recent_files_key(
            state,
            virtual_key,
            modifiers,
        ));
    }
    if state.shell.w6.file_structure.open {
        return Some(super::file_structure::handle_file_structure_key(
            state,
            virtual_key,
            modifiers,
        ));
    }
    if state.shell.w6.quick_open.open {
        return match handle_quick_open_key(&mut state.shell.w6.quick_open, virtual_key, modifiers) {
            QuickOpenInputOutcome::Ignored => None,
            QuickOpenInputOutcome::Handled | QuickOpenInputOutcome::Dismissed => Some(true),
            QuickOpenInputOutcome::Accepted(accepted) => {
                if let Err(err) = apply_quick_open_accept(state, accepted) {
                    state.shell.notice = Some(err);
                }
                Some(true)
            }
        };
    }
    if !super::has_blocking_overlay(state)
        && let Some(mode) = match_quick_open_shortcut(virtual_key, modifiers)
    {
        state.shell.suppress_ctrl_char = match virtual_key {
            0x4E => Some('n'),
            0x41 => Some('a'),
            0x47 => Some('g'),
            0x45 => Some('e'),
            0x50 => Some('p'),
            _ => None,
        };
        if mode == crate::workbench_app::quick_open::QuickOpenMode::RecentFiles {
            super::recent_files::open_recent_files(state);
        } else if mode == crate::workbench_app::quick_open::QuickOpenMode::Symbols
            && virtual_key == super::file_structure::VK_F12
        {
            super::file_structure::open_file_structure(state);
        } else {
            open_quick_open(state, mode);
        }
        return Some(true);
    }
    if state.shell.w6.find_in_files_open
        && let Some(handled) =
            search_modal::handle_find_in_files_modal_key(state, virtual_key, modifiers)
    {
        return Some(handled);
    }
    if let Some(handled) = search_modal::handle_search_aux_key(state, virtual_key, modifiers) {
        return Some(handled);
    }
    None
}

/// Returns the Quick Open mode for a global shortcut chord when no blocking overlay is open.
pub(super) fn match_global_quick_open_shortcut(
    state: &WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<crate::workbench_app::quick_open::QuickOpenMode> {
    if super::has_blocking_overlay(state) {
        return None;
    }
    match_quick_open_shortcut(virtual_key, modifiers)
}

/// Routes key-down while the unified Quick Open modal is open, without spelling/apply.
pub(super) fn route_quick_open_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> QuickOpenInputOutcome {
    handle_quick_open_key(&mut state.shell.w6.quick_open, virtual_key, modifiers)
}

/// Routes committed text into the unified Quick Open modal search query.
pub(super) fn route_quick_open_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_quick_open_text(&mut state.shell.w6.quick_open, text);
}

/// Handles `Esc`/`Enter`/`Backspace` inside the inline `F2` rename dialog.
pub(super) fn handle_rename_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        super::VK_ESCAPE => {
            state.shell.w6.explorer_rename_prompt = None;
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                c.explorer_ops_mut().cancel_inline_name_input();
            }
            crate::workbench_app::emit::project::explorer::set_inline_name_mirror(None);
        }
        super::VK_RETURN => {
            if let Err(err) =
                crate::workbench_app::messages::explorer_tabs_ops::confirm_explorer_rename(state)
            {
                state.shell.notice = Some(err);
            }
        }
        super::VK_BACK => {
            if let Some((_, draft)) = state.shell.w6.explorer_rename_prompt.as_mut() {
                draft.pop();
            }
        }
        _ => {}
    }
    true
}

/// Handles `Esc`/`Enter` for the 2nd-stage permanent-delete modal, defaulting `Enter` to Cancel.
fn handle_permanent_delete_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    if matches!(virtual_key, super::VK_ESCAPE | super::VK_RETURN) {
        state.shell.statusbar_picker.permanent_delete_confirm = None;
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            c.explorer_ops_mut().state_mut().cancel_trash();
        }
    }
    true
}

/// Handles `Esc`/`Enter` inside the OS Recycle Bin confirmation dialog.
pub(super) fn handle_trash_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        super::VK_ESCAPE => {
            state.shell.w6.explorer_trash_confirm = None;
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                c.explorer_ops_mut().state_mut().cancel_trash();
            }
        }
        super::VK_RETURN => {
            if let Err(err) =
                crate::workbench_app::messages::explorer_tabs_ops::confirm_explorer_trash(state)
            {
                state.shell.notice = Some(err);
            }
        }
        _ => {}
    }
    true
}

/// Handles keystrokes while the centered `KeyChordRecorder` modal is open.
pub(super) fn handle_key_recorder_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    if virtual_key == super::VK_ESCAPE {
        state.shell.w6.floating_picker.recorder.cancel();
        return true;
    }
    if virtual_key == super::VK_RETURN {
        crate::workbench_app::messages::chrome_layout::confirm_key_recorder(state);
        return true;
    }
    let Some(stroke) = format_recorded_stroke(virtual_key, modifiers) else {
        return true;
    };
    let keymap =
        crate::workbench_app::messages::settings_h3::settings_draft::keymap::current(state);
    let action_id = state.shell.w6.floating_picker.recorder.action_id.clone();
    let mut overrides = keymap.overrides;
    overrides.retain(|binding| binding.action_id != action_id);
    overrides.push(
        crate::workbench_app::picker::key_recorder::RecordedBinding {
            action_id,
            chord: stroke.clone(),
            when: String::new(),
        },
    );
    let existing =
        crate::workbench_app::emit::overlays::keymap_settings::effective_bindings_for_preset(
            keymap.preset,
            &overrides,
        )
        .into_iter()
        .filter(|binding| !binding.negated)
        .map(
            |binding| crate::workbench_app::picker::key_recorder::RecordedBinding {
                action_id: binding.action,
                chord: kode_core::keymap::format_chord(&binding.chord),
                when: binding
                    .when
                    .map_or_else(String::new, |expr| expr.format_canonical()),
            },
        )
        .collect::<Vec<_>>();
    state
        .shell
        .w6
        .floating_picker
        .recorder
        .capture_stroke(stroke, &existing, "");
    true
}

/// Formats a non-modifier Win32 virtual key + modifiers into canonical chord notation.
fn format_recorded_stroke(virtual_key: u32, modifiers: u16) -> Option<String> {
    if matches!(virtual_key, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C) {
        return None;
    }
    let key_name = match virtual_key {
        0x30..=0x39 | 0x41..=0x5A => (virtual_key as u8 as char).to_string(),
        0x70..=0x7B => format!("F{}", virtual_key - 0x6F),
        0x20 => "Space".to_owned(),
        0x08 => "Backspace".to_owned(),
        0x2E => "Delete".to_owned(),
        0x09 => "Tab".to_owned(),
        0xBC => ",".to_owned(),
        0xBE => ".".to_owned(),
        0xBF => "/".to_owned(),
        0xBD => "-".to_owned(),
        0xBB => "=".to_owned(),
        0xC0 => "`".to_owned(),
        0x25 => "Left".to_owned(),
        0x26 => "Up".to_owned(),
        0x27 => "Right".to_owned(),
        0x28 => "Down".to_owned(),
        _ => return None,
    };
    let mut parts = Vec::with_capacity(5);
    if modifiers & super::MOD_CONTROL != 0 {
        parts.push("Ctrl");
    }
    if modifiers & super::MOD_ALT != 0 {
        parts.push("Alt");
    }
    if modifiers & super::MOD_SHIFT != 0 {
        parts.push("Shift");
    }
    if modifiers & super::MOD_META != 0 {
        parts.push("Meta");
    }
    parts.push(&key_name);
    Some(parts.join("+"))
}

/// Routes committed scalar text into Explorer rename, Quick Open, or Search filter/replace fields.
pub(super) fn handle_w8_text(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    if state.shell.w6.floating_picker.recorder.active {
        return Some(true);
    }
    if state.shell.settings_open {
        return None;
    }
    if state.shell.w6.explorer_rename_prompt.is_some() {
        if let Some(handled) = super::explorer_view::handle_inline_name_text(state, text) {
            return Some(handled);
        }
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if let Some((_, draft)) = state.shell.w6.explorer_rename_prompt.as_mut() {
            draft.push_str(&filtered);
        }
        return Some(true);
    }
    if state.shell.w6.recent_files.open {
        return Some(super::recent_files::handle_recent_files_text(state, text));
    }
    if state.shell.w6.file_structure.open {
        return Some(super::file_structure::handle_file_structure_text(state, text));
    }
    if state.shell.w6.quick_open.open {
        if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
            && super::filter::is_suppressed_chord_text(text, suppressed)
        {
            return Some(true);
        }
        let _ = handle_quick_open_text(&mut state.shell.w6.quick_open, text);
        return Some(true);
    }
    use crate::workbench_app::shell_state::ActiveInput;
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return None;
    }
    state.shell.w6.search_view.sync_specs_to_inputs();
    match state.shell.active_input {
        ActiveInput::SearchInclude => {
            state.shell.w6.search_view.modal.include_input.insert_text(&filtered);
            state.shell.w6.search_view.sync_inputs_to_specs();
            super::filter::restart_search(state);
            Some(true)
        }
        ActiveInput::SearchExclude => {
            state.shell.w6.search_view.modal.exclude_input.insert_text(&filtered);
            state.shell.w6.search_view.sync_inputs_to_specs();
            super::filter::restart_search(state);
            Some(true)
        }
        ActiveInput::SearchReplace => {
            state.shell.w6.search_view.modal.replace_input.insert_text(&filtered);
            state.shell.w6.search_view.sync_inputs_to_specs();
            Some(true)
        }
        _ => None,
    }
}
