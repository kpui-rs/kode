// @author kongweiguang
#![deny(unsafe_code)]

//! Stages keymap edits inside the same transaction as the Settings form.

pub(crate) use crate::workbench_app::input::keymap as keymap_resolver;

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::chrome_layout::W10Msg;
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::picker::key_recorder::UserKeymapFile;

/// Captures applied shortcuts before opening a new settings transaction.
pub(super) fn initialize(state: &mut WorkbenchState) {
    let live = live_keymap(state);
    if let Some(session) = state.shell.settings.draft_session.as_mut() {
        session.initialize_keymap(live);
    }
}

/// Restores persisted shortcuts once when startup settings are hydrated.
pub(crate) fn hydrate_applied(state: &mut WorkbenchState) {
    let current = live_keymap(state);
    let saved = state.shell.settings.stored_keymap(&current);
    publish(state, &saved);
}

/// Returns pending shortcuts when the dialog is active, otherwise the applied shortcuts.
pub(crate) fn current(state: &WorkbenchState) -> UserKeymapFile {
    state.shell.settings.draft_session.as_ref().map_or_else(
        || live_keymap(state),
        |session| session.keymap_draft.clone(),
    )
}

/// Applies a committed snapshot to the palette and all live shortcut viewers.
pub(super) fn publish(state: &mut WorkbenchState, keymap: &UserKeymapFile) {
    state.shell.w6.keymap_preset = keymap.preset;
    state
        .shell
        .w6
        .keymap_overrides
        .clone_from(&keymap.overrides);
    state.shell.w6.keymap_override_count = keymap.overrides.len();
    crate::workbench_app::messages::chrome_layout::sync_quick_open_keymap(state);
    if state.shell.w6.quick_open.open {
        state.shell.w6.quick_open.refresh_results();
    }
}

/// Handles legacy keymap routes only while the settings draft owns their changes.
pub(crate) fn reduce(state: &mut WorkbenchState, message: W10Msg) -> bool {
    if !state.shell.settings_open {
        return false;
    }
    match message {
        W10Msg::SelectKeymapPreset(index) => {
            state.shell.settings.open_dropdown = None;
            if let Some(preset) = KeymapPreset::ALL.get(index as usize).copied() {
                let mut next = current(state);
                next.preset = preset;
                stage(state, next);
            }
        }
        W10Msg::ResetKeymapOverrides => stage(state, UserKeymapFile::default()),
        W10Msg::OpenKeyRecorder(index) => open_recorder(state, index),
        W10Msg::ConfirmKeyRecorder => {
            confirm(state);
        }
        W10Msg::CancelKeyRecorder => state.shell.w6.floating_picker.recorder.cancel(),
        _ => return false,
    }
    true
}

/// Captures a shortcut against the draft without modifying the applied keymap.
pub(crate) fn confirm(state: &mut WorkbenchState) -> bool {
    if !state.shell.settings_open {
        return false;
    }
    let chord = state.shell.w6.floating_picker.recorder.chord_string();
    if let Some(reason) =
        crate::workbench_app::emit::overlays::settings::keymap_reserved::reserved_chord_label(
            &chord,
        )
    {
        state.shell.w6.floating_picker.recorder.conflict_warning = Some(
            crate::workbench_app::emit::overlays::settings::keymap_reserved::conflict_warning(
                reason,
            ),
        );
        return true;
    }
    if let Some(binding) = state.shell.w6.floating_picker.recorder.confirm("") {
        let mut next = current(state);
        let _collides = keymap_resolver::resolve_chord(
            next.preset,
            &next.overrides,
            keymap_resolver::FocusScope::Editor,
            &binding.chord,
        );
        next.upsert_override(binding);
        stage(state, next);
    }
    true
}

/// Removes the draft override for one visible shortcut row, restoring its preset chord.
pub(super) fn clear_index(state: &mut WorkbenchState, index: usize) {
    let keymap = current(state);
    let Some(command) = crate::workbench_app::emit::overlays::keymap_settings::recordable_action_id(
        keymap.preset,
        &keymap.overrides,
        index,
    ) else {
        return;
    };
    clear_action(state, &command);
}

/// Removes the draft override for `action_id` without changing any other binding.
pub(super) fn clear_action(state: &mut WorkbenchState, action_id: &str) {
    let mut next = current(state);
    let before = next.overrides.len();
    next.overrides
        .retain(|binding| binding.action_id != action_id);
    if next.overrides.len() != before {
        stage(state, next);
    }
}

/// Starts a fresh capture; the existing chord remains visible on the underlying row.
fn open_recorder(state: &mut WorkbenchState, index: u64) {
    let keymap = current(state);
    let Some(command) = crate::workbench_app::emit::overlays::keymap_settings::recordable_action_id(
        keymap.preset,
        &keymap.overrides,
        index as usize,
    ) else {
        return;
    };
    state
        .shell
        .w6
        .floating_picker
        .open_inline_recorder(command, String::new());
}

/// Keeps a failed JSONC edit inside the dialog and leaves the previous draft intact.
fn stage(state: &mut WorkbenchState, next: UserKeymapFile) {
    if let Some(session) = state.shell.settings.draft_session.as_mut()
        && let Err(error) = session.update_keymap(next)
    {
        session.error = Some(error);
    }
}

/// Reads live values as a single snapshot for defaults and non-Settings callers.
fn live_keymap(state: &WorkbenchState) -> UserKeymapFile {
    UserKeymapFile {
        preset: state.shell.w6.keymap_preset,
        overrides: state.shell.w6.keymap_overrides.clone(),
    }
}

/// Switches Settings text focus exclusively onto the Keymap inline filter input.
pub(super) fn focus_filter(state: &mut WorkbenchState) {
    state.shell.settings.search_focused = false;
    state.shell.settings.search_select_all = false;
    state.shell.settings.keymap_filter.focused = true;
}

/// Clears the Keymap inline filter query, resets scroll to the top, and keeps focus inside it.
pub(super) fn clear_filter(state: &mut WorkbenchState) {
    state.shell.settings.search_focused = false;
    state.shell.settings.search_select_all = false;
    state.shell.settings.keymap_filter.clear_keeping_focus();
    state.shell.w6.settings_body_scroll = 0;
}

/// Drops Keymap filter focus whenever navigation leaves the Keymap page.
pub(super) fn blur_filter_if_off_page(state: &mut WorkbenchState) {
    let on_keymap = state.shell.settings.draft_session.as_ref().is_some_and(|s| {
        s.navigation.current()
            == crate::workbench_app::emit::overlays::settings::schema::SettingsPageId::KeymapOverview
    });
    if !on_keymap {
        state.shell.settings.keymap_filter.blur();
    }
}
