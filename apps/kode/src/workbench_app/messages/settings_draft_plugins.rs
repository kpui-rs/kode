// @author kongweiguang
#![deny(unsafe_code)]

//! Live route actions (`0x2800..=0x29FF`) for Settings -> Plugins manager controls.

#[path = "settings_draft_plugins_fields.rs"]
mod setting_fields;
pub(crate) use setting_fields::{
    PLUGIN_SETTING_DEC_BASE, PLUGIN_SETTING_EDIT_BASE, PLUGIN_SETTING_RESET_ALL,
    PLUGIN_SETTING_RESET_BASE, blur_plugin_setting_input, is_plugin_setting_editing,
};

use super::WorkbenchState;
use super::settings_h3::settings_draft::edit;
use crate::workbench_app::emit::overlays::settings::pages_plugins::state::{
    self as view_state, PluginDetailTab, PluginFunnelFilter,
};
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::quick_open::plugin_commands::PluginCommandEntry;
use crate::workbench_app::services::plugin_service::PluginFilterTab;
use crate::workbench_app::shell_state::plugins_config::{PluginOptInPolicy, PluginSettingsConfig};
use kode_core::i18n::ArgValue;

pub(crate) const PLUGIN_RELOAD: u64 = 0x2800;
pub(crate) const PLUGIN_OPEN_FOLDER: u64 = 0x2801;
pub(crate) const PLUGIN_TOGGLE_GEAR_MENU: u64 = 0x2802;
pub(crate) const PLUGIN_CLOSE_GEAR_MENU: u64 = 0x2803;
pub(crate) const PLUGIN_INSTALL_FROM_DISK: u64 = 0x2804;
pub(crate) const PLUGIN_CYCLE_FILTER: u64 = 0x2805;
pub(crate) const PLUGIN_TOGGLE_INSTALLED_GROUP: u64 = 0x2806;
pub(crate) const PLUGIN_TOGGLE_BUNDLED_GROUP: u64 = 0x2807;
pub(crate) const PLUGIN_TAB_OVERVIEW: u64 = 0x2808;
pub(crate) const PLUGIN_TAB_INFO: u64 = 0x2809;
pub(crate) const PLUGIN_TOGGLE_SELECTED: u64 = 0x280A;
pub(crate) const PLUGIN_TAB_SETTINGS: u64 = 0x280B;
pub(crate) const PLUGIN_FILTER_ALL: u64 = 0x2810;
pub(crate) const PLUGIN_FILTER_INSTALLED: u64 = 0x2811;
pub(crate) const PLUGIN_FILTER_BUILTIN: u64 = 0x2812;
pub(crate) const PLUGIN_FILTER_USER: u64 = 0x2813;
pub(crate) const PLUGIN_SELECT_BASE: u64 = 0x2840;
pub(crate) const PLUGIN_TOGGLE_BASE: u64 = 0x2880;
pub(crate) const PLUGIN_THEME_BASE: u64 = 0x28C0;
const TABLE_SPAN: u64 = 0x40;

/// Dispatches Settings -> Plugins actions; returns `true` if `raw` belonged to `0x2800..=0x28FF`.
pub(crate) fn try_reduce(state: &mut WorkbenchState, raw: u64) -> bool {
    match raw {
        PLUGIN_RELOAD => reload_plugins(state),
        PLUGIN_OPEN_FOLDER => open_plugins_folder(state),
        PLUGIN_TOGGLE_GEAR_MENU => view_state::update(|s| s.gear_menu_open = !s.gear_menu_open),
        PLUGIN_CLOSE_GEAR_MENU => view_state::close_gear_menu(),
        PLUGIN_INSTALL_FROM_DISK => install_from_disk_hint(state),
        PLUGIN_CYCLE_FILTER => cycle_filter(state),
        PLUGIN_TOGGLE_INSTALLED_GROUP => {
            view_state::update(|s| s.installed_expanded = !s.installed_expanded);
            state.shell.w6.settings_body_scroll = 0;
        }
        PLUGIN_TOGGLE_BUNDLED_GROUP => {
            view_state::update(|s| s.bundled_expanded = !s.bundled_expanded);
            state.shell.w6.settings_body_scroll = 0;
        }
        PLUGIN_TAB_OVERVIEW => view_state::update(|s| s.detail_tab = PluginDetailTab::Overview),
        PLUGIN_TAB_SETTINGS => view_state::update(|s| s.detail_tab = PluginDetailTab::Settings),
        PLUGIN_TAB_INFO => view_state::update(|s| s.detail_tab = PluginDetailTab::AdditionalInfo),
        PLUGIN_TOGGLE_SELECTED => toggle_selected_plugin(state),
        PLUGIN_FILTER_ALL => set_filter(state, PluginFilterTab::All, PluginFunnelFilter::All),
        PLUGIN_FILTER_INSTALLED => {
            set_filter(state, PluginFilterTab::Installed, PluginFunnelFilter::Installed);
        }
        PLUGIN_FILTER_BUILTIN => {
            set_filter(state, PluginFilterTab::Builtin, PluginFunnelFilter::Bundled);
        }
        PLUGIN_FILTER_USER => {
            set_filter(state, PluginFilterTab::User, PluginFunnelFilter::Installed);
        }
        _ if (PLUGIN_SELECT_BASE..PLUGIN_SELECT_BASE + TABLE_SPAN).contains(&raw) => {
            view_state::close_gear_menu();
            select_plugin_by_index(state, (raw - PLUGIN_SELECT_BASE) as usize);
        }
        _ if (PLUGIN_TOGGLE_BASE..PLUGIN_TOGGLE_BASE + TABLE_SPAN).contains(&raw) => {
            view_state::close_gear_menu();
            toggle_plugin_by_index(state, (raw - PLUGIN_TOGGLE_BASE) as usize);
        }
        _ if (PLUGIN_THEME_BASE..PLUGIN_THEME_BASE + TABLE_SPAN).contains(&raw) => {
            view_state::close_gear_menu();
            apply_plugin_theme(state, (raw - PLUGIN_THEME_BASE) as usize);
        }
        _ => return setting_fields::try_reduce_setting_field(state, raw),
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

/// Keeps `selected_id` inside the filtered visible slice so reducer state matches the detail pane.
fn sync_selected_plugin_to_visible(
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    query: &str,
    funnel: PluginFunnelFilter,
) {
    let next_id = {
        let snap = controller.plugin_snapshot();
        let visible = view_state::visible_plugins(snap, query, funnel);
        let still_visible = snap
            .selected_id
            .as_deref()
            .is_some_and(|id| visible.iter().any(|desc| desc.manifest.id.as_str() == id));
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
    view_state::close_gear_menu();
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let query = active_settings_query(state);
    let funnel = view_state::view_state().funnel_filter;
    let missing_active_theme = if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.sync_plugins_from_settings(&source);
        sync_selected_plugin_to_visible(&mut controller, &query, funnel);
        if let Some(notice) = controller.plugin_snapshot().last_message.clone() {
            state.shell.notice = Some(notice);
        }
        let selected = &state.shell.settings.v5.selected_theme_id;
        selected.starts_with("plugin:")
            && controller
                .plugin_snapshot()
                .find_plugin_theme(selected)
                .is_none()
    } else {
        false
    };
    if missing_active_theme {
        let fallback = builtin_fallback_for_polarity(state.shell.theme);
        let cfg = PluginSettingsConfig::hydrate_from_jsonc(&source);
        persist_plugin_toggle_settings(
            state,
            &cfg.to_disabled_json_array(),
            &cfg.to_enabled_json_array(),
            Some(fallback),
        );
    }
    sync_quick_open_commands(state);
}

fn open_plugins_folder(state: &mut WorkbenchState) {
    view_state::close_gear_menu();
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

fn install_from_disk_hint(state: &mut WorkbenchState) {
    view_state::close_gear_menu();
    if let Ok(controller) = state.controller.try_borrow() {
        match controller.open_plugins_folder() {
            Ok(path) => {
                let display = kode_core::format_display_path(&path);
                state.shell.notice = Some(tr_args(
                    "settings-plugins-install-disk-hint",
                    &[("path", ArgValue::Str(&display))],
                ));
            }
            Err(err) => {
                state.shell.notice = Some(err);
            }
        }
    }
}

fn cycle_filter(state: &mut WorkbenchState) {
    view_state::close_gear_menu();
    let next = view_state::view_state().funnel_filter.next();
    set_filter(state, next.to_tab(), next);
}

fn set_filter(state: &mut WorkbenchState, filter: PluginFilterTab, funnel: PluginFunnelFilter) {
    view_state::update(|s| s.funnel_filter = funnel);
    let query = active_settings_query(state);
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.set_plugins_filter(filter);
        sync_selected_plugin_to_visible(&mut controller, &query, funnel);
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

fn toggle_selected_plugin(state: &mut WorkbenchState) {
    let idx = state.controller.try_borrow().ok().and_then(|controller| {
        let snap = controller.plugin_snapshot();
        let selected = snap.selected_descriptor()?;
        snap.descriptors
            .iter()
            .position(|d| d.manifest.id == selected.manifest.id)
    });
    if let Some(idx) = idx {
        toggle_plugin_by_index(state, idx);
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

    let fallback_theme = if !next_enabled {
        active_plugin_theme_fallback(state, &plugin_id)
    } else {
        None
    };
    persist_plugin_toggle_settings(state, &disabled_json, &enabled_json, fallback_theme);
    sync_quick_open_commands(state);
}

fn builtin_fallback_for_polarity(
    polarity: crate::workbench_app::theme::UiTheme,
) -> (&'static str, &'static str, crate::workbench_app::theme::UiTheme) {
    if polarity == crate::workbench_app::theme::UiTheme::Dark {
        ("kode-dark", "\"dark\"", crate::workbench_app::theme::UiTheme::Dark)
    } else {
        ("kode-light", "\"light\"", crate::workbench_app::theme::UiTheme::Light)
    }
}

fn active_plugin_theme_fallback(
    state: &WorkbenchState,
    plugin_id: &str,
) -> Option<(&'static str, &'static str, crate::workbench_app::theme::UiTheme)> {
    let prefix = format!("plugin:{}:", plugin_id.to_ascii_lowercase());
    state
        .shell
        .settings
        .v5
        .selected_theme_id
        .starts_with(&prefix)
        .then(|| builtin_fallback_for_polarity(state.shell.theme))
}

/// Updates draft, persisted `settings.jsonc`, and baseline together so toggles leave no dirty draft.
fn persist_plugin_toggle_settings(
    state: &mut WorkbenchState,
    disabled_json: &str,
    enabled_json: &str,
    fallback_theme: Option<(&'static str, &'static str, crate::workbench_app::theme::UiTheme)>,
) {
    edit(&mut state.shell.settings, "plugins.disabled", disabled_json);
    edit(&mut state.shell.settings, "plugins.enabled", enabled_json);
    if let Some((fallback, polarity_lit, polarity)) = fallback_theme {
        let lit = format!("\"{fallback}\"");
        state.shell.settings.v5.selected_theme_id = fallback.to_owned();
        state.shell.settings.theme = polarity;
        edit(&mut state.shell.settings, "workbench.colorTheme", &lit);
        edit(&mut state.shell.settings, "workbench.themeId", &lit);
        edit(&mut state.shell.settings, "workbench.theme", polarity_lit);
    }
    if state.shell.settings.file_path.is_some() {
        let _ = state.shell.settings.apply_jsonc_update("plugins.disabled", disabled_json);
        let _ = state.shell.settings.apply_jsonc_update("plugins.enabled", enabled_json);
        if let Some((fallback, polarity_lit, _)) = fallback_theme {
            let lit = format!("\"{fallback}\"");
            let _ = state.shell.settings.apply_jsonc_update("workbench.colorTheme", &lit);
            let _ = state.shell.settings.apply_jsonc_update("workbench.themeId", &lit);
            let _ = state.shell.settings.apply_jsonc_update("workbench.theme", polarity_lit);
        }
        if let Some(session) = state.shell.settings.draft_session.as_mut() {
            session.persisted_baseline.jsonc_source = state.shell.settings.jsonc_source.clone();
            if let Some((fallback, _, polarity)) = fallback_theme {
                session.draft.v5.selected_theme_id = fallback.to_owned();
                session.draft.theme = polarity;
                session.persisted_baseline.v5.selected_theme_id = fallback.to_owned();
                session.persisted_baseline.theme = polarity;
                session.live_preview_override = None;
            }
        }
    }
}

/// Applies one active plugin-contributed color theme inside Settings -> Appearance.
pub(crate) fn apply_plugin_theme(state: &mut WorkbenchState, idx: usize) {
    let selected = state.controller.try_borrow().ok().and_then(|controller| {
        let entry = controller.plugin_snapshot().plugin_theme_at(idx)?;
        let is_dark = crate::workbench_app::services::plugin_service::is_plugin_theme_dark(entry);
        Some((entry.id.clone(), entry.name.clone(), is_dark))
    });
    let Some((id, name, is_dark)) = selected else {
        return;
    };
    let polarity = if is_dark {
        crate::workbench_app::theme::UiTheme::Dark
    } else {
        crate::workbench_app::theme::UiTheme::Light
    };
    let id_lit = format!("\"{id}\"");
    edit(&mut state.shell.settings, "workbench.colorTheme", &id_lit);
    edit(&mut state.shell.settings, "workbench.themeId", &id_lit);
    edit(
        &mut state.shell.settings,
        "workbench.theme",
        if is_dark { "\"dark\"" } else { "\"light\"" },
    );
    state.shell.settings.v5.selected_theme_id = id;
    state.shell.theme = polarity;
    state.shell.settings.theme = polarity;
    state.shell.settings.open_dropdown = None;
    state.shell.notice = Some(tr_args(
        "common-settings-theme-switched",
        &[("name", ArgValue::Str(&name))],
    ));
}
