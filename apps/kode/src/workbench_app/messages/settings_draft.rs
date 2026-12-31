// @author kongweiguang
#![deny(unsafe_code)]

//! Settings dialog transitions are centralized so no editable control writes immediately.

#[path = "settings_draft_fields.rs"]
mod fields;
#[path = "settings_draft_keymap.rs"]
pub(crate) mod keymap;
#[path = "settings_draft_lsp.rs"]
mod lsp_actions;

pub(crate) use lsp_actions::{
    FMT_CANCEL_INSTALL, FMT_INSTALL_BASE, FORMAT_DOCUMENT, LSP_CANCEL_INSTALL, LSP_INSTALL_BASE,
    LSP_REFRESH, LSP_RESTART_BASE, LSP_TOGGLE_LANG_BASE, TOGGLE_FORMAT_ON_SAVE,
};

use super::SettingsH3Action;
use crate::workbench_app::emit::overlays::settings::schema::SettingsPageId;
use crate::workbench_app::messages::WorkbenchState;
pub(crate) use fields::{TOGGLE_INSERT_FINAL_NEWLINE, TOGGLE_TRIM_TRAILING_WHITESPACE_ON_SAVE, edit, enter_custom_font_input, is_custom_font_editing, preview_polarity, reduce_field};
use fields::{NumericFieldInput, edit_h3, parse_font_size_field};

pub(crate) const APPLY: u64 = 0x2000;
pub(crate) const OK: u64 = 0x2001;
pub(crate) const CANCEL: u64 = 0x2002;
pub(crate) const BACK: u64 = 0x2003;
pub(crate) const FORWARD: u64 = 0x2004;
pub(crate) const RELOAD: u64 = 0x2005;
pub(crate) const OVERWRITE: u64 = 0x2006;
pub(crate) const KEEP_EDITING: u64 = 0x2007;
pub(crate) const TOGGLE_STATUSBAR: u64 = 0x2008;
pub(crate) const TOGGLE_GIT_REPOSITORY_HOOKS: u64 = 0x2009;
pub(crate) const SELECT_PAGE: u64 = 0x2100;
pub(crate) const TOGGLE_CATEGORY: u64 = 0x2200;
pub(crate) const FOCUS_FONT_SIZE: u64 = 0x2300;
pub(crate) const FOCUS_CUSTOM_FONT: u64 = 0x2330;
pub(crate) const FOCUS_SEARCH: u64 = 0x2310;
pub(crate) const CLEAR_SEARCH: u64 = 0x2320;
pub(crate) const FOCUS_KEYMAP_FILTER: u64 = 0x2340;
pub(crate) const CLEAR_KEYMAP_FILTER: u64 = 0x2350;
pub(crate) const CLEAR_KEYMAP_BINDING: u64 = 0x2400;
pub(crate) const CLEAR_RECORDER_BINDING: u64 = 0x2500;
pub(crate) const TOGGLE_DROPDOWN: u64 = 0x2600;
pub(crate) const CLOSE_DROPDOWN: u64 = 0x26FF;

/// Opens the dialog from one authoritative baseline for menu and keyboard entry points.
pub(crate) fn open(state: &mut WorkbenchState) {
    state.shell.close_popup();
    state.shell.w6.close_settings();
    state.shell.overflow_zone = None;
    state.shell.settings_open = true;
    state.shell.settings_category = 0;
    state.shell.w6.explorer_filter_focused = false;
    let s = &mut state.shell.settings;
    s.search_query.clear(); s.search_focused = false; s.search_select_all = false;
    s.keymap_filter.reset();
    s.font_size_editing = false; s.font_size_saved_query.clear(); s.font_size_show_range = false;
    s.open_dropdown = None;
    state.shell.w6.settings_body_scroll = 0;
    state.shell.w6.settings_tree_scroll = 0;
    if let Ok(controller) = state.controller.try_borrow() {
        state.shell.settings.lsp_status_label = controller.lsp_status_label();
    }
    lsp_actions::trigger_catalog_probes(state);
    if let Err(error) = state.shell.settings.begin_draft() {
        state.shell.notice = Some(error);
    }
    keymap::initialize(state);
}

/// Discards uncommitted values and revokes any temporary palette preview.
pub(crate) fn cancel(state: &mut WorkbenchState) {
    state.shell.w6.floating_picker.recorder.cancel();
    if let Some(mut session) = state.shell.settings.draft_session.take() {
        session.cancel();
        state.shell.theme = session.persisted_baseline.theme;
        state.shell.settings.theme = session.persisted_baseline.theme;
        state.shell.settings.v5.selected_theme_id =
            session.persisted_baseline.v5.selected_theme_id.clone();
        state.shell.settings.v5.follow_system_theme =
            session.persisted_baseline.v5.follow_system_theme;
        state.shell.settings.v5.ui_scale_pct = session.persisted_baseline.v5.ui_scale_pct;
        state.shell.settings.v5.ui_font_size = session.persisted_baseline.v5.ui_font_size;
        state.shell.settings.font_size = session.persisted_baseline.font_size;
        crate::workbench_app::i18n::set_app_locale(session.applied_locale);
        crate::workbench_app::typography::install_from_config(
            &session.persisted_baseline.v5.font_config,
            session.persisted_baseline.font_size,
        );
        state.shell.commit_composer.refresh_placeholder();
    }
    let s = &mut state.shell.settings;
    s.search_query.clear(); s.search_focused = false; s.search_select_all = false;
    s.keymap_filter.reset();
    s.font_size_editing = false; s.font_size_saved_query.clear(); s.font_size_show_range = false;
    s.open_dropdown = None;
    state.shell.settings_open = false;
}

/// Discards a draft when another modal supersedes Settings.
pub(crate) fn close_if_open(state: &mut WorkbenchState) {
    if state.shell.settings_open {
        cancel(state);
    }
}

/// Adapts historical category messages to the shared page history.
pub(crate) fn select_legacy(state: &mut WorkbenchState, index: usize) {
    state.shell.settings_category = index;
    if let Some(session) = state.shell.settings.draft_session.as_mut() {
        session
            .navigation
            .select(SettingsPageId::from_legacy(index));
    }
}

/// Handles dialog routes before legacy reducers can perform immediate filesystem writes.
pub(crate) fn try_reduce_action(
    state: &mut WorkbenchState,
    raw: u64,
) -> Option<Result<(), String>> {
    if !state.shell.settings_open {
        return None;
    }
    if handle_text_field_action(state, raw) {
        return Some(Ok(()));
    }
    blur_font_size_field(state);
    if reduce_dropdown_action(state, raw) {
        return Some(Ok(()));
    }
    if reduce_dialog_action(state, raw) || reduce_navigation_action(state, raw) {
        state.shell.settings.open_dropdown = None;
        return Some(Ok(()));
    }
    let action = SettingsH3Action::decode(raw)?;
    if matches!(action, SettingsH3Action::AbsorbCardClick) {
        return None;
    }
    state.shell.settings.open_dropdown = None;
    if matches!(
        action,
        SettingsH3Action::OpenJson | SettingsH3Action::OpenInTab
    ) {
        open_json(state);
        return Some(Ok(()));
    }
    if matches!(action, SettingsH3Action::SetFontFamilyPreset(idx) if idx as usize >= kode_core::workbench::MONO_FONT_PRESETS.len()) {
        // Selecting `Custom` opens the editable font-family input without writing a fake literal.
        enter_custom_font_input(&mut state.shell.settings);
        return Some(Ok(()));
    }
    edit_h3(state, action);
    Some(Ok(()))
}

/// Opens, toggles, or dismisses the single active Settings dropdown menu.
fn reduce_dropdown_action(state: &mut WorkbenchState, raw: u64) -> bool {
    use crate::workbench_app::emit::overlays::settings::dropdown::SettingsDropdownId;
    if raw == CLOSE_DROPDOWN {
        state.shell.settings.open_dropdown = None;
        return true;
    }
    if raw & 0xff00 == TOGGLE_DROPDOWN {
        if let Some(id) = SettingsDropdownId::from_raw((raw & 0xff) as u8) {
            state.shell.settings.open_dropdown = if state.shell.settings.open_dropdown == Some(id) {
                None
            } else {
                Some(id)
            };
        }
        return true;
    }
    false
}

/// Routes the shared text-input slot between Settings search and the numeric font-size field.
fn handle_text_field_action(state: &mut WorkbenchState, raw: u64) -> bool {
    match raw {
        FOCUS_FONT_SIZE => {
            fields::blur_custom_font_input(&mut state.shell.settings);
            state.shell.settings.keymap_filter.blur();
            if !state.shell.settings.font_size_editing {
                let cur = state.shell.settings.settings_view().font_size.to_string();
                let s = &mut state.shell.settings;
                s.font_size_saved_query = std::mem::replace(&mut s.search_query, cur);
                s.font_size_editing = true;
                s.font_size_show_range = false;
                s.search_focused = true;
            }
            true
        }
        FOCUS_CUSTOM_FONT => {
            if state.shell.settings.font_size_editing && !is_custom_font_editing(&state.shell.settings) {
                blur_font_size_field(state);
            }
            state.shell.settings.keymap_filter.blur();
            enter_custom_font_input(&mut state.shell.settings);
            true
        }
        FOCUS_SEARCH => {
            blur_font_size_field(state);
            state.shell.settings.keymap_filter.blur();
            state.shell.settings.search_focused = true;
            true
        }
        CLEAR_SEARCH => {
            blur_font_size_field(state);
            state.shell.settings.keymap_filter.blur();
            let s = &mut state.shell.settings;
            s.search_query.clear();
            s.search_select_all = false;
            s.search_focused = true;
            true
        }
        FOCUS_KEYMAP_FILTER => { blur_font_size_field(state); keymap::focus_filter(state); true }
        CLEAR_KEYMAP_FILTER => { blur_font_size_field(state); keymap::clear_filter(state); true }
        CLEAR_RECORDER_BINDING => {
            blur_font_size_field(state);
            let action = state.shell.w6.floating_picker.recorder.action_id.clone();
            if !action.is_empty() {
                keymap::clear_action(state, &action);
            }
            state.shell.w6.floating_picker.recorder.cancel();
            true
        }
        _ if raw & 0xff00 == CLEAR_KEYMAP_BINDING => {
            blur_font_size_field(state);
            keymap::clear_index(state, (raw & 0xff) as usize);
            true
        }
        _ => false,
    }
}

/// Commits an in-progress numeric edit; empty or out-of-range input keeps the prior value and
/// leaves the supported range hint visible instead of silently clamping.
fn blur_font_size_field(state: &mut WorkbenchState) {
    if !state.shell.settings.font_size_editing {
        return;
    }
    if fields::try_blur_aux_text_field(state) {
        return;
    }
    let raw = state.shell.settings.search_query.clone();
    let mut parsed = None;
    let mut invalid = false;
    match parse_font_size_field(&raw) {
        NumericFieldInput::Value(px) => parsed = Some(px),
        NumericFieldInput::Empty | NumericFieldInput::OutOfRange => invalid = true,
    }
    if let Some(px) = parsed {
        edit(
            &mut state.shell.settings,
            "editor.fontSize",
            &px.to_string(),
        );
    }
    state.shell.settings.font_size_show_range = invalid;
    state.shell.settings.search_query =
        std::mem::take(&mut state.shell.settings.font_size_saved_query);
    state.shell.settings.font_size_editing = false;
    state.shell.settings.search_focused = false;
}

enum SaveMode {
    Apply,
    Ok,
    Overwrite,
}

/// Applies footer and conflict commands without allowing failed writes to close the dialog.
fn reduce_dialog_action(state: &mut WorkbenchState, raw: u64) -> bool {
    match raw {
        APPLY => apply(state, SaveMode::Apply),
        OK => apply(state, SaveMode::Ok),
        CANCEL => cancel(state),
        BACK | FORWARD => {
            if let Some(s) = state.shell.settings.draft_session.as_mut() { s.navigation.step(raw == FORWARD); }
            keymap::blur_filter_if_off_page(state);
        }
        RELOAD => reload(state),
        OVERWRITE => apply(state, SaveMode::Overwrite),
        KEEP_EDITING => {
            if let Some(session) = state.shell.settings.draft_session.as_mut() {
                session.keep_editing();
            }
        }
        TOGGLE_GIT_REPOSITORY_HOOKS => {
            let current = state
                .shell
                .settings
                .settings_view()
                .git_allow_repository_hooks;
            edit(
                &mut state.shell.settings,
                "git.allowRepositoryHooks",
                &(!current).to_string(),
            );
        }
        TOGGLE_STATUSBAR => {
            let current = state
                .shell
                .settings
                .settings_view()
                .statusbar_visibility
                .hidden_bits();
            let value = if current == 0 { 1022 } else { 0 };
            edit(
                &mut state.shell.settings,
                "workbench.statusBar.hidden",
                &value.to_string(),
            );
        }
        _ => return fields::try_reduce_editor_toggle(state, raw) || lsp_actions::try_reduce(state, raw) || super::super::settings_draft_plugins::try_reduce(state, raw),
    }
    true
}

/// Applies tree navigation independently of the preference draft.
fn reduce_navigation_action(state: &mut WorkbenchState, raw: u64) -> bool {
    if raw & 0xff00 == SELECT_PAGE {
        if let Some(page) = SettingsPageId::from_raw((raw & 0xff) as u8)
            && let Some(session) = state.shell.settings.draft_session.as_mut()
        {
            session.navigation.select(page);
            if matches!(
                page,
                SettingsPageId::LanguagesLsp | SettingsPageId::EditorFormatting
            ) {
                lsp_actions::trigger_catalog_probes(state);
            }
        }
        keymap::blur_filter_if_off_page(state);
        state.shell.w6.settings_body_scroll = 0;
        return true;
    }
    if raw & 0xff00 == TOGGLE_CATEGORY {
        let index = (raw & 0xff) as usize;
        if let Some(session) = state.shell.settings.draft_session.as_mut()
            && let Some(expanded) = session.navigation.expanded.get_mut(index)
        {
            *expanded = !*expanded;
        }
        return true;
    }
    false
}

/// Applies or overwrites, keeping the dialog open whenever publication did not succeed.
fn apply(state: &mut WorkbenchState, mode: SaveMode) {
    let overwrite = matches!(mode, SaveMode::Overwrite);
    let close_after = matches!(mode, SaveMode::Ok);
    let Some(mut session) = state.shell.settings.draft_session.take() else {
        return;
    };
    if !overwrite && !session.is_dirty() {
        state.shell.settings.draft_session = Some(session);
        if close_after {
            cancel(state);
        }
        return;
    }
    let mut succeeded = if overwrite {
        session.overwrite()
    } else {
        session.apply()
    };
    if succeeded {
        let hooks_allowed = session.persisted_baseline.git_allow_repository_hooks;
        let mut committed = session.persisted_baseline.clone_without_session();
        committed.search_query.clone_from(&state.shell.settings.search_query);
        committed.search_focused = state.shell.settings.search_focused;
        committed.keymap_filter = state.shell.settings.keymap_filter.clone();
        state.shell.settings = committed;
        state.shell.settings.font_size_editing = false;
        state.shell.settings.font_size_saved_query.clear();
        state.shell.settings.font_size_show_range = false;
        state.shell.theme = state.shell.settings.theme;
        if let Ok(mut controller) = state.controller.try_borrow_mut() {
            controller.set_git_allow_repository_hooks(hooks_allowed);
        }
        keymap::publish(state, &session.keymap_baseline);
        if let Err(error) = sync_services(state) {
            session.error = Some(error);
            succeeded = false;
        } else {
            session.applied_locale = crate::workbench_app::i18n::app_locale();
        }
    }
    state.shell.settings.draft_session = Some(session);
    if succeeded && close_after {
        cancel(state);
    }
}

/// Reloads the disk snapshot and applies its already-persisted values to running services.
fn reload(state: &mut WorkbenchState) {
    let Some(mut session) = state.shell.settings.draft_session.take() else {
        return;
    };
    if session.reload_disk() {
        let hooks_allowed = session.persisted_baseline.git_allow_repository_hooks;
        if let Ok(mut controller) = state.controller.try_borrow_mut() {
            controller.set_git_allow_repository_hooks(hooks_allowed);
        }
        keymap::publish(state, &session.keymap_baseline);
        let mut baseline = session.persisted_baseline.clone_without_session();
        baseline.search_query.clone_from(&state.shell.settings.search_query);
        baseline.search_focused = state.shell.settings.search_focused;
        baseline.keymap_filter = state.shell.settings.keymap_filter.clone();
        state.shell.settings = baseline;
        state.shell.settings.font_size_editing = false;
        state.shell.settings.font_size_saved_query.clear();
        state.shell.settings.font_size_show_range = false;
        state.shell.theme = state.shell.settings.theme;
        if let Err(error) = sync_services(state) {
            session.error = Some(error);
        } else {
            session.applied_locale = crate::workbench_app::i18n::app_locale();
        }
    }
    state.shell.settings.draft_session = Some(session);
}

/// Updates services only after the new snapshot has reached disk.
fn sync_services(state: &mut WorkbenchState) -> Result<(), String> {
    let settings = &state.shell.settings;
    let showing_ignored = !settings.respect_ignore_rules;
    {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| crate::workbench_app::i18n::tr("settings-draft-services-error"))?;
        controller.set_ignored_files_visible(showing_ignored)?;
        controller.set_terminal_confirm_close(settings.confirm_close);
        controller.set_git_auto_refresh(settings.git_auto_refresh);
        controller.set_git_allow_repository_hooks(settings.git_allow_repository_hooks);
        controller.set_lsp_enabled(settings.lsp_enabled);
        controller.set_save_actions_policy(crate::workbench_app::controller::editor_ops::SaveActionsPolicy { trim_trailing_whitespace: settings.trim_trailing_whitespace_on_save, insert_final_newline: settings.insert_final_newline });
        let row_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(
            settings.font_size,
        ));
        controller.set_editor_row_height_px(row_h);
        controller.refresh_open_settings_file(settings);
    }
    crate::workbench_app::typography::install_from_config(
        &settings.v5.font_config,
        settings.font_size,
    );
    state.shell.show_ignored_files = showing_ignored;
    if let Ok(root) = kode_core::workbench::JsoncParser.parse(&settings.jsonc_source)
        && let Some(locale) = root
            .get("workbench.locale")
            .and_then(|value| value.as_str())
    {
        crate::workbench_app::i18n::apply_locale_setting(locale);
        state.shell.commit_composer.refresh_placeholder();
    }
    lsp_actions::sync_to_controller(state);
    Ok(())
}

/// Opens the configured settings file while preserving any unapplied dialog edits.
fn open_json(state: &mut WorkbenchState) {
    let Some(session) = state.shell.settings.draft_session.as_mut() else {
        return;
    };
    let path = match session.ensure_editor_file() {
        Ok(path) => path,
        Err(error) => {
            session.error = Some(error);
            return;
        }
    };
    let dirty = session.is_dirty();
    let mut settings = session.persisted_baseline.clone_without_session();
    settings.file_path = Some(path.clone());
    let opened = state
        .controller
        .try_borrow_mut()
        .map_err(|error| error.to_string())
        .and_then(|mut controller| controller.open_settings_file(&settings).map(|_| ()));
    match opened {
        Ok(()) => {
            state.shell.settings.file_path = Some(path);
            if !dirty {
                cancel(state);
                state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
            }
        }
        Err(error) => {
            if let Some(session) = state.shell.settings.draft_session.as_mut() {
                session.error = Some(error);
            }
        }
    }
}
