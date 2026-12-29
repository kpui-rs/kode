// @author kongweiguang
#![deny(unsafe_code)]

//! Live route actions for Settings -> Language Servers and Editor -> Formatting.

use kode_lsp::{BUILTIN_FORMATTERS, PRIMARY_LSP_SERVERS};

use super::edit;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::lsp_config::{FormatterConfig, LspLanguageConfig};

pub(crate) const TOGGLE_FORMAT_ON_SAVE: u64 = 0x2700;
pub(crate) const FORMAT_DOCUMENT: u64 = 0x2701;
pub(crate) const LSP_REFRESH: u64 = 0x2702;
pub(crate) const LSP_CANCEL_INSTALL: u64 = 0x2703;
pub(crate) const FMT_CANCEL_INSTALL: u64 = 0x2704;
pub(crate) const LSP_TOGGLE_LANG_BASE: u64 = 0x2710;
pub(crate) const LSP_INSTALL_BASE: u64 = 0x2730;
pub(crate) const LSP_RESTART_BASE: u64 = 0x2750;
pub(crate) const FMT_INSTALL_BASE: u64 = 0x2770;
const TABLE_SPAN: u64 = 0x20;

/// Dispatches Settings LSP and Formatting controls; returns `true` if `raw` was handled.
pub(super) fn try_reduce(state: &mut WorkbenchState, raw: u64) -> bool {
    match raw {
        TOGGLE_FORMAT_ON_SAVE => toggle_format_on_save(state),
        FORMAT_DOCUMENT => {
            let _ = crate::workbench_app::messages::reduce_tools::format_save::format_selection_or_document(state);
        }
        LSP_REFRESH => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.request_settings_catalog_probes();
            }
        }
        LSP_CANCEL_INSTALL => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.cancel_lsp_server_install();
            }
        }
        FMT_CANCEL_INSTALL => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.cancel_formatter_install();
            }
        }
        _ if (LSP_TOGGLE_LANG_BASE..LSP_TOGGLE_LANG_BASE + TABLE_SPAN).contains(&raw) => {
            let idx = (raw - LSP_TOGGLE_LANG_BASE) as usize;
            toggle_language(state, idx);
        }
        _ if (LSP_INSTALL_BASE..LSP_INSTALL_BASE + TABLE_SPAN).contains(&raw) => {
            let idx = (raw - LSP_INSTALL_BASE) as usize;
            install_lsp_server(state, idx);
        }
        _ if (LSP_RESTART_BASE..LSP_RESTART_BASE + TABLE_SPAN).contains(&raw) => {
            let idx = (raw - LSP_RESTART_BASE) as usize;
            restart_lsp_server(state, idx);
        }
        _ if (FMT_INSTALL_BASE..FMT_INSTALL_BASE + TABLE_SPAN).contains(&raw) => {
            let idx = (raw - FMT_INSTALL_BASE) as usize;
            install_formatter(state, idx);
        }
        _ => return false,
    }
    true
}

/// Schedules background catalog probes whenever Settings opens or selects LSP/Formatting.
pub(super) fn trigger_catalog_probes(state: &mut WorkbenchState) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.request_settings_catalog_probes();
    }
}

/// Starts catalog probing when the draft enables LSP before any probe has settled.
pub(super) fn trigger_catalog_probes_if_needed(state: &mut WorkbenchState) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let snap = controller.lsp_manager_snapshot();
        if !snap.probing && !snap.has_resolved_paths() {
            controller.request_settings_catalog_probes();
        }
    }
}

/// Synchronizes draft-free catalog preferences to the live controller after Apply/OK/Reload.
pub(super) fn sync_to_controller(state: &mut WorkbenchState) {
    let enabled = state.shell.settings.lsp_enabled;
    let source = state.shell.settings.jsonc_source.clone();
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.sync_lsp_catalog_for_settings(enabled, &source);
        state.shell.settings.lsp_status_label = controller.lsp_status_label();
    }
}

fn toggle_format_on_save(state: &mut WorkbenchState) {
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let current = FormatterConfig::hydrate_from_jsonc(&source).format_on_save;
    let next = !current;
    edit(
        &mut state.shell.settings,
        "editor.formatOnSave",
        if next { "true" } else { "false" },
    );
}

fn toggle_language(state: &mut WorkbenchState, idx: usize) {
    let Some(&server_name) = PRIMARY_LSP_SERVERS.get(idx) else {
        return;
    };
    let Some(spec) = kode_lsp::BUILTIN_SERVERS
        .iter()
        .find(|spec| spec.server_name == server_name)
    else {
        return;
    };
    let Some(&primary_lang) = spec.languages.first() else {
        return;
    };
    let source = state.shell.settings.settings_view().jsonc_source.clone();
    let mut cfg = LspLanguageConfig::hydrate_from_jsonc(&source);
    let currently_enabled = cfg.is_language_enabled(true, primary_lang);
    let next_enabled = !currently_enabled;
    for &lang in spec.languages {
        cfg.set_language_enabled(lang, next_enabled);
    }
    edit(
        &mut state.shell.settings,
        "lsp.disabledLanguages",
        &cfg.to_disabled_json_array(),
    );
}

fn install_lsp_server(state: &mut WorkbenchState, idx: usize) {
    let Some(&server_name) = PRIMARY_LSP_SERVERS.get(idx) else {
        return;
    };
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && let Err(error) = controller.start_lsp_server_install(server_name)
    {
        state.shell.notice = Some(error);
    }
}

fn restart_lsp_server(state: &mut WorkbenchState, idx: usize) {
    let Some(&server_name) = PRIMARY_LSP_SERVERS.get(idx) else {
        return;
    };
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.restart_lsp_server(server_name);
        state.shell.settings.lsp_status_label = controller.lsp_status_label();
    }
}

fn install_formatter(state: &mut WorkbenchState, idx: usize) {
    let Some(spec) = BUILTIN_FORMATTERS.get(idx) else {
        return;
    };
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && let Err(error) = controller.start_formatter_install(spec.formatter_id)
    {
        state.shell.notice = Some(error);
    }
}
