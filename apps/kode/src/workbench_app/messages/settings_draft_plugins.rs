// @author kongweiguang
#![deny(unsafe_code)]

//! Live route actions (`0x2800..=0x28FF`) for Settings -> Plugins manager controls.

use super::WorkbenchState;
use super::settings_h3::settings_draft::edit;
use crate::workbench_app::quick_open::plugin_commands::PluginCommandEntry;
use crate::workbench_app::services::plugin_service::PluginFilterTab;
use crate::workbench_app::shell_state::plugins_config::{PluginOptInPolicy, PluginSettingsConfig};

pub(crate) const PLUGIN_RELOAD: u64 = 0x2800;
pub(crate) const PLUGIN_OPEN_FOLDER: u64 = 0x2801;
pub(crate) const PLUGIN_FILTER_ALL: u64 = 0x2810;
pub(crate) const PLUGIN_FILTER_INSTALLED: u64 = 0x2811;
pub(crate) const PLUGIN_FILTER_BUILTIN: u64 = 0x2812;
pub(crate) const PLUGIN_FILTER_USER: u64 = 0x2813;
pub(crate) const PLUGIN_SELECT_BASE: u64 = 0x2840;
pub(crate) const PLUGIN_TOGGLE_BASE: u64 = 0x2880;
const TABLE_SPAN: u64 = 0x40;

/// Dispatches Settings -> Plugins actions; returns `true` if `raw` belonged to `0x2800..=0x28FF`.
pub(crate) fn try_reduce(state: &mut WorkbenchState, raw: u64) -> bool {
    match raw {
        PLUGIN_RELOAD => reload_plugins(state),
        PLUGIN_OPEN_FOLDER => open_plugins_folder(state),
        PLUGIN_FILTER_ALL => set_filter(state, PluginFilterTab::All),
        PLUGIN_FILTER_INSTALLED => set_filter(state, PluginFilterTab::Installed),
        PLUGIN_FILTER_BUILTIN => set_filter(state, PluginFilterTab::Builtin),
        PLUGIN_FILTER_USER => set_filter(state, PluginFilterTab::User),
        _ if (PLUGIN_SELECT_BASE..PLUGIN_SELECT_BASE + TABLE_SPAN).contains(&raw) => {
            select_plugin_by_index(state, (raw - PLUGIN_SELECT_BASE) as usize);
        }
        _ if (PLUGIN_TOGGLE_BASE..PLUGIN_TOGGLE_BASE + TABLE_SPAN).contains(&raw) => {
            toggle_plugin_by_index(state, (raw - PLUGIN_TOGGLE_BASE) as usize);
        }
        _ => return false,
    }
    true
}

/// Syncs active plugin commands into the Quick Open modal immediately after state changes.
pub(crate) fn sync_quick_open_commands(state: &mut WorkbenchState) {
    if let Ok(controller) = state.controller.try_borrow() {
        let entries = PluginCommandEntry::from_snapshot(controller.plugin_snapshot());
        state.shell.w6.quick_open.set_plugin_commands(entries);
    }
}

fn active_settings_query(state: &WorkbenchState) -> String {
    if state.shell.settings.font_size_editing {
        String::new()
    } else {
        state.shell.settings.search_query.clone()
    }
}

/// Keeps `selected_id` inside the filtered visible slice so reducer state matches the detail card.
fn sync_selected_plugin_to_visible(
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    query: &str,
) {
    let next_id = {
        let snap = controller.plugin_snapshot();
        let visible = snap.filtered_descriptors(query);
        let still_visible = snap.selected_id.as_deref().is_some_and(|id| {
            visible
                .iter()
                .any(|desc| desc.manifest.id.as_str() == id)
        });
        if still_visible {
            None
        } else {
            visible
                .first()
                .map(|desc| desc.manifest.id.as_str().to_owned())
        }
    };
    if let Some(id) = next_id {
        controller.select_plugin(id);
    }
}

fn reload_plugins(state: &mut WorkbenchState) {
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let query = active_settings_query(state);
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.sync_plugins_from_settings(&source);
        sync_selected_plugin_to_visible(&mut controller, &query);
        let msg = controller.plugin_snapshot().last_message.clone();
        if let Some(notice) = msg {
            state.shell.notice = Some(notice);
        }
    }
    sync_quick_open_commands(state);
}

fn open_plugins_folder(state: &mut WorkbenchState) {
    if let Ok(controller) = state.controller.try_borrow() {
        match controller.open_plugins_folder() {
            Ok(path) => {
                state.shell.notice = Some(format!(
                    "Plugins folder: {}",
                    kode_core::format_display_path(&path)
                ));
            }
            Err(err) => {
                state.shell.notice = Some(err);
            }
        }
    }
}

fn set_filter(state: &mut WorkbenchState, filter: PluginFilterTab) {
    let query = active_settings_query(state);
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.set_plugins_filter(filter);
        sync_selected_plugin_to_visible(&mut controller, &query);
    }
    state.shell.w6.settings_body_scroll = 0;
}

fn select_plugin_by_index(state: &mut WorkbenchState, idx: usize) {
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && let Some(desc) = controller.plugin_snapshot().descriptors.get(idx)
    {
        let id = desc.manifest.id.as_str().to_owned();
        controller.select_plugin(id);
    }
}

fn toggle_plugin_by_index(state: &mut WorkbenchState, idx: usize) {
    let target = state.controller.try_borrow().ok().and_then(|controller| {
        let desc = controller.plugin_snapshot().descriptors.get(idx)?;
        Some((
            desc.manifest.id.as_str().to_owned(),
            desc.enabled,
            desc.source.is_workspace()
                || desc
                    .manifest
                    .capabilities
                    .iter()
                    .any(|cap| !cap.is_declarative_safe()),
        ))
    });
    let Some((plugin_id, currently_enabled, requires_opt_in)) = target else {
        return;
    };
    let next_enabled = !currently_enabled;
    let applied = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "controller busy".to_owned())
        .and_then(|mut controller| controller.set_plugin_enabled(&plugin_id, next_enabled));
    if let Err(err) = applied {
        state.shell.notice = Some(err);
        return;
    }

    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let mut cfg = PluginSettingsConfig::hydrate_from_jsonc(&source);
    let opt_in = if requires_opt_in {
        PluginOptInPolicy::RequiresOptIn
    } else {
        PluginOptInPolicy::Standard
    };
    cfg.set_plugin_enabled(&plugin_id, next_enabled, opt_in);
    let disabled_json = cfg.to_disabled_json_array();
    let enabled_json = cfg.to_enabled_json_array();

    // Update live draft AND persist immediately so live toggles survive even without clicking OK.
    edit(&mut state.shell.settings, "plugins.disabled", &disabled_json);
    edit(&mut state.shell.settings, "plugins.enabled", &enabled_json);
    if state.shell.settings.file_path.is_some() {
        let _ = state
            .shell
            .settings
            .apply_jsonc_update("plugins.disabled", &disabled_json);
        let _ = state
            .shell
            .settings
            .apply_jsonc_update("plugins.enabled", &enabled_json);
        if let Some(session) = state.shell.settings.draft_session.as_mut() {
            session.persisted_baseline.jsonc_source = state.shell.settings.jsonc_source.clone();
        }
    }
    sync_quick_open_commands(state);
}
