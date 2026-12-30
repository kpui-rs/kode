// @author kongweiguang
#![deny(unsafe_code)]

//! Draft-safe reducers and inline text-input helpers for plugin-contributed settings.

use kode_core::plugins::{PluginSettingField, PluginSettingFieldKind};

use super::WorkbenchState;
use crate::workbench_app::messages::settings_h3::settings_draft::edit;
use crate::workbench_app::emit::overlays::settings::pages_plugins::settings_tab::flatten_plugin_fields;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::shell_state::plugins_config::{PluginSettingValue, PluginSettingsValues};

/// Prefix marking `font_size_saved_query` as owned by a plugin string setting input.
pub(crate) const PLUGIN_SETTING_SAVED_PREFIX: &str = "\x1ePSET:";

pub(crate) const PLUGIN_SETTING_EDIT_BASE: u64 = 0x2900;
pub(crate) const PLUGIN_SETTING_RESET_BASE: u64 = 0x2940;
pub(crate) const PLUGIN_SETTING_DEC_BASE: u64 = 0x2980;
pub(crate) const PLUGIN_SETTING_RESET_ALL: u64 = 0x29C0;
const FIELD_SPAN: u64 = 0x40;

/// Returns whether the inline Settings text buffer currently edits `(plugin_id, field_key)`.
#[must_use]
pub(crate) fn is_plugin_setting_editing(
    settings: &SettingsState,
    plugin_id: &str,
    field_key: &str,
) -> bool {
    let Some((pid, key, _)) = parse_saved_tag(&settings.font_size_saved_query) else {
        return false;
    };
    settings.font_size_editing && pid == plugin_id && key == field_key
}

/// Dispatches `0x2900..=0x29C0` plugin setting field actions against the isolated Settings draft.
pub(super) fn try_reduce_setting_field(state: &mut WorkbenchState, raw: u64) -> bool {
    if (PLUGIN_SETTING_EDIT_BASE..PLUGIN_SETTING_EDIT_BASE + FIELD_SPAN).contains(&raw) {
        edit_setting_field(state, (raw - PLUGIN_SETTING_EDIT_BASE) as usize, 1);
        return true;
    }
    if (PLUGIN_SETTING_DEC_BASE..PLUGIN_SETTING_DEC_BASE + FIELD_SPAN).contains(&raw) {
        edit_setting_field(state, (raw - PLUGIN_SETTING_DEC_BASE) as usize, -1);
        return true;
    }
    if (PLUGIN_SETTING_RESET_BASE..PLUGIN_SETTING_RESET_BASE + FIELD_SPAN).contains(&raw) {
        reset_setting_field(state, (raw - PLUGIN_SETTING_RESET_BASE) as usize);
        return true;
    }
    if raw == PLUGIN_SETTING_RESET_ALL {
        reset_all_selected_settings(state);
        return true;
    }
    false
}

/// Commits an active plugin string setting text input back into the isolated Settings draft.
pub(crate) fn blur_plugin_setting_input(state: &mut WorkbenchState) -> bool {
    if !state.shell.settings.font_size_editing {
        return false;
    }
    let Some((plugin_id, field_key, saved_search)) =
        parse_saved_tag(&state.shell.settings.font_size_saved_query)
            .map(|(p, k, s)| (p.to_owned(), k.to_owned(), s.to_owned()))
    else {
        return false;
    };
    let typed = std::mem::replace(&mut state.shell.settings.search_query, saved_search);
    state.shell.settings.font_size_saved_query.clear();
    state.shell.settings.font_size_editing = false;
    state.shell.settings.search_focused = false;
    state.shell.settings.search_select_all = false;

    let schema = state.controller.try_borrow().ok().and_then(|controller| {
        let desc = controller
            .plugin_snapshot()
            .descriptors
            .iter()
            .find(|d| d.manifest.id.as_str() == plugin_id)?;
        flatten_plugin_fields(desc)
            .into_iter()
            .find(|f| f.key == field_key)
            .cloned()
    });
    if let Some(field) = schema {
        write_plugin_setting(state, &plugin_id, &field, PluginSettingValue::String(typed));
    }
    true
}

fn edit_setting_field(state: &mut WorkbenchState, field_idx: usize, int_delta: i64) {
    let Some((plugin_id, field)) = selected_field(state, field_idx) else {
        return;
    };
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let values = PluginSettingsValues::hydrate_from_jsonc(&source);
    let current = values.resolve(&plugin_id, &field);
    match &field.kind {
        PluginSettingFieldKind::Bool => {
            let next = !current.as_bool().unwrap_or(false);
            write_plugin_setting(state, &plugin_id, &field, PluginSettingValue::Bool(next));
        }
        PluginSettingFieldKind::Choice(options) => {
            if options.is_empty() {
                return;
            }
            let cur_str = current.as_str().unwrap_or("");
            let pos = options.iter().position(|opt| opt == cur_str).unwrap_or(0);
            let next = options[(pos + 1) % options.len()].clone();
            write_plugin_setting(state, &plugin_id, &field, PluginSettingValue::String(next));
        }
        PluginSettingFieldKind::Int => {
            let next = current.as_int().unwrap_or(0).saturating_add(int_delta);
            write_plugin_setting(state, &plugin_id, &field, PluginSettingValue::Int(next));
        }
        PluginSettingFieldKind::String => {
            let initial = current.as_str().unwrap_or("").to_owned();
            enter_string_editing(&mut state.shell.settings, &plugin_id, &field.key, initial);
        }
    }
}

fn reset_setting_field(state: &mut WorkbenchState, field_idx: usize) {
    let Some((plugin_id, field)) = selected_field(state, field_idx) else {
        return;
    };
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let mut values = PluginSettingsValues::hydrate_from_jsonc(&source);
    values.reset_field(&plugin_id, &field.key);
    let literal = values.to_json_literal();
    edit(&mut state.shell.settings, "pluginSettings", &literal);
}

fn reset_all_selected_settings(state: &mut WorkbenchState) {
    let plugin_id = state.controller.try_borrow().ok().and_then(|controller| {
        controller
            .plugin_snapshot()
            .selected_descriptor()
            .map(|d| d.manifest.id.as_str().to_owned())
    });
    let Some(plugin_id) = plugin_id else {
        return;
    };
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let mut values = PluginSettingsValues::hydrate_from_jsonc(&source);
    values.reset_plugin(&plugin_id);
    let literal = values.to_json_literal();
    edit(&mut state.shell.settings, "pluginSettings", &literal);
}

fn selected_field(
    state: &WorkbenchState,
    field_idx: usize,
) -> Option<(String, PluginSettingField)> {
    let controller = state.controller.try_borrow().ok()?;
    let desc = controller.plugin_snapshot().selected_descriptor()?;
    if !desc.enabled {
        return None;
    }
    let field = flatten_plugin_fields(desc).into_iter().nth(field_idx)?;
    Some((desc.manifest.id.as_str().to_owned(), field.clone()))
}

fn write_plugin_setting(
    state: &mut WorkbenchState,
    plugin_id: &str,
    field: &PluginSettingField,
    value: PluginSettingValue,
) {
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let mut values = PluginSettingsValues::hydrate_from_jsonc(&source);
    values.set_value(plugin_id, field, value);
    let literal = values.to_json_literal();
    edit(&mut state.shell.settings, "pluginSettings", &literal);
}

fn enter_string_editing(
    settings: &mut SettingsState,
    plugin_id: &str,
    field_key: &str,
    initial: String,
) {
    let saved = std::mem::take(&mut settings.search_query);
    settings.font_size_saved_query =
        format!("{PLUGIN_SETTING_SAVED_PREFIX}{plugin_id}\x1e{field_key}\x1e{saved}");
    settings.search_query = initial;
    settings.font_size_editing = true;
    settings.font_size_show_range = false;
    settings.search_focused = true;
    settings.search_select_all = false;
}

fn parse_saved_tag(raw: &str) -> Option<(&str, &str, &str)> {
    let rest = raw.strip_prefix(PLUGIN_SETTING_SAVED_PREFIX)?;
    let (plugin_id, after_pid) = rest.split_once('\x1e')?;
    let (field_key, saved_search) = after_pid.split_once('\x1e')?;
    Some((plugin_id, field_key, saved_search))
}
