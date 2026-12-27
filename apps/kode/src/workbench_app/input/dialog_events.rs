// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 8 event bridge for Quick Open shortcuts/modal, `FolderDialogResult`, and `HostActionError`.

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
                state.shell.w6.quick_open.apply_index_snapshot(snapshot);
                return None;
            }
            None
        }
        _ => None,
    }
}

/// Dismisses the topmost active modal, prompt, popup, or Settings overlay.
pub(crate) fn dismiss_overlays(state: &mut WorkbenchState) -> bool {
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && controller.pending_close_report().is_some()
    {
        controller.cancel_pending_close();
        return true;
    }
    if state.shell.new_entry_prompt.take().is_some() {
        return true;
    }
    let mut changed = false;
    if state.shell.open_popup.take().is_some() {
        changed = true;
    }
    if state.shell.overflow_zone.take().is_some() {
        changed = true;
    }
    if state.shell.w6.tab_menu.is_open() {
        state.shell.w6.tab_menu.close();
        changed = true;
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
    if had_hover || had_drag {
        return true;
    }
    if state.shell.w6.explorer_menu_target.take().is_some() {
        changed = true;
    }
    if state.shell.w6.explorer_rename_prompt.take().is_some() {
        changed = true;
    }
    if state.shell.w6.explorer_trash_confirm.take().is_some() {
        changed = true;
    }
    if state.shell.w6.quick_open.open {
        state.shell.w6.quick_open.close();
        changed = true;
    }
    if state.shell.w6.floating_picker.recorder.active {
        state.shell.w6.floating_picker.recorder.active = false;
        changed = true;
    }
    if state.shell.w6.floating_picker.open {
        state.shell.w6.floating_picker.open = false;
        changed = true;
    }
    if state.shell.w6.find_in_files_open {
        state.shell.w6.find_in_files_open = false;
        changed = true;
    }
    if state.shell.w6.rebase_dialog.take().is_some() {
        changed = true;
    }
    if state.shell.settings_open {
        crate::workbench_app::messages::settings_h3::settings_draft::cancel(state);
        changed = true;
    }
    if super::chrome_shortcuts::dismiss_top_w10_overlay(state) {
        changed = true;
    }
    if super::diff_lsp_events::dismiss_top_w9_overlay(state) {
        changed = true;
    }
    changed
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
        return Some(handle_rename_key(state, virtual_key));
    }
    if state.shell.w6.explorer_trash_confirm.is_some() {
        return Some(handle_trash_key(state, virtual_key));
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
            _ => None,
        };
        open_quick_open(state, mode);
        return Some(true);
    }
    if virtual_key == super::VK_BACK {
        return handle_search_aux_backspace(state);
    }
    None
}

/// Handles `Esc`/`Enter`/`Backspace` inside the inline `F2` rename dialog.
fn handle_rename_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        super::VK_ESCAPE => state.shell.w6.explorer_rename_prompt = None,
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

/// Handles `Esc`/`Enter` inside the OS Recycle Bin confirmation dialog.
fn handle_trash_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        super::VK_ESCAPE => state.shell.w6.explorer_trash_confirm = None,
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

/// Handles `Backspace` for Search Include Glob, Exclude Glob, and Replace input fields.
fn handle_search_aux_backspace(state: &mut WorkbenchState) -> Option<bool> {
    use crate::workbench_app::shell_state::ActiveInput;
    match state.shell.active_input {
        ActiveInput::SearchInclude => {
            let changed = state
                .shell
                .w6
                .search_view
                .filters
                .include_spec
                .pop()
                .is_some();
            if changed {
                super::filter::restart_search(state);
            }
            Some(changed)
        }
        ActiveInput::SearchExclude => {
            let changed = state
                .shell
                .w6
                .search_view
                .filters
                .exclude_spec
                .pop()
                .is_some();
            if changed {
                super::filter::restart_search(state);
            }
            Some(changed)
        }
        ActiveInput::SearchReplace => Some(
            state
                .shell
                .w6
                .search_view
                .replace
                .replacement
                .pop()
                .is_some(),
        ),
        _ => None,
    }
}

/// Handles keystrokes while the centered `KeyChordRecorder` modal is open.
fn handle_key_recorder_key(state: &mut WorkbenchState, virtual_key: u32, modifiers: u16) -> bool {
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
fn handle_w8_text(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    if state.shell.w6.floating_picker.recorder.active {
        return Some(true);
    }
    if state.shell.settings_open {
        return None;
    }
    if state.shell.w6.explorer_rename_prompt.is_some() {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if let Some((_, draft)) = state.shell.w6.explorer_rename_prompt.as_mut() {
            draft.push_str(&filtered);
        }
        return Some(true);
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
    match state.shell.active_input {
        ActiveInput::SearchInclude => {
            state
                .shell
                .w6
                .search_view
                .filters
                .include_spec
                .push_str(&filtered);
            super::filter::restart_search(state);
            Some(true)
        }
        ActiveInput::SearchExclude => {
            state
                .shell
                .w6
                .search_view
                .filters
                .exclude_spec
                .push_str(&filtered);
            super::filter::restart_search(state);
            Some(true)
        }
        ActiveInput::SearchReplace => {
            state
                .shell
                .w6
                .search_view
                .replace
                .replacement
                .push_str(&filtered);
            Some(true)
        }
        _ => None,
    }
}
