// @author kongweiguang
#![deny(unsafe_code)]

//! Wave H / WP-H3 typed route actions and real reducers for all 16-category Settings controls.

#[path = "settings_draft.rs"]
pub(crate) mod settings_draft;

use kode_core::workbench::{MONO_FONT_PRESETS, UiDensity};
use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState};

use super::reduce::controller_mut;
use super::{WorkbenchMsg, WorkbenchState};
use crate::theme::KodeThemeId;
use crate::workbench_app::theme::UiTheme;

/// Every interactive WP-H3 Settings action encoded into a single compact `Route<u64>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsH3Action {
    SetThemePreset(u8),
    ToggleFollowSystemTheme,
    SetFontFamilyPreset(u8),
    SetFontSizePreset(u8),
    ToggleFontLigatures,
    SetUiDensity(u8),
    ToggleModule(u8),
    OpenJson,
    OpenInTab,
    ExportSettings,
    ImportSettings,
    AbsorbCardClick,
    SetRenderBackend(u8),
    SetLocale(u8),
    ResetToDefaults,
    SetIconTheme(u8),
    ResetSettingKey(u8),
    ToggleGitInlineBlame,
    SetWindowBackdrop(u8),
    SetRenderWhitespace(u8),
    SetCursorStyle(u8),
    SetUiZoom(u8),
    SetUiFontSize(u8),
    SetAppearanceMode(u8),
    SetThemeFamily(u8),
}

impl SettingsH3Action {
    /// Encodes an action into a stable 64-bit route payload.
    pub(crate) const fn encode(self) -> u64 {
        match self {
            Self::SetThemePreset(idx) => 0x0100 | (idx as u64),
            Self::ToggleFollowSystemTheme => 0x0200,
            Self::SetFontFamilyPreset(idx) => 0x0300 | (idx as u64),
            Self::SetFontSizePreset(px) => 0x0400 | (px as u64),
            Self::ToggleFontLigatures => 0x0500,
            Self::SetUiDensity(idx) => 0x0600 | (idx as u64),
            Self::ToggleModule(idx) => 0x0700 | (idx as u64),
            Self::OpenJson => 0x0800,
            Self::OpenInTab => 0x0900,
            Self::ExportSettings => 0x0A00,
            Self::ImportSettings => 0x0B00,
            Self::AbsorbCardClick => 0x0D00,
            Self::SetRenderBackend(idx) => 0x0E00 | (idx as u64),
            Self::SetLocale(idx) => 0x0F00 | (idx as u64),
            Self::ResetToDefaults => 0x1000,
            Self::SetIconTheme(idx) => 0x1100 | (idx as u64),
            Self::ResetSettingKey(code) => 0x1200 | (code as u64),
            Self::ToggleGitInlineBlame => 0x1300,
            Self::SetWindowBackdrop(idx) => 0x1400 | (idx as u64),
            Self::SetRenderWhitespace(idx) => 0x1500 | (idx as u64),
            Self::SetCursorStyle(idx) => 0x1510 | (idx as u64),
            Self::SetUiZoom(idx) => 0x1600 | (idx as u64),
            Self::SetUiFontSize(idx) => 0x1610 | (idx as u64),
            Self::SetAppearanceMode(idx) => 0x1700 | (idx as u64),
            Self::SetThemeFamily(idx) => 0x1800 | (idx as u64),
        }
    }

    /// Decodes a 64-bit route payload safely without panicking on unknown values.
    pub(crate) const fn decode(raw: u64) -> Option<Self> {
        let tag = raw & 0xFF00;
        let val = (raw & 0x00FF) as u8;
        match tag {
            0x0100 if val < 12 => Some(Self::SetThemePreset(val)),
            0x0200 => Some(Self::ToggleFollowSystemTheme),
            0x0300 if val <= 6 => Some(Self::SetFontFamilyPreset(val)),
            0x0400 if val >= 12 && val <= 24 => Some(Self::SetFontSizePreset(val)),
            0x0500 => Some(Self::ToggleFontLigatures),
            0x0600 if val < 3 => Some(Self::SetUiDensity(val)),
            0x0700 if val < 7 => Some(Self::ToggleModule(val)),
            0x0800 => Some(Self::OpenJson),
            0x0900 => Some(Self::OpenInTab),
            0x0A00 => Some(Self::ExportSettings),
            0x0B00 => Some(Self::ImportSettings),
            0x0D00 => Some(Self::AbsorbCardClick),
            0x0E00 if val < 3 => Some(Self::SetRenderBackend(val)),
            0x0F00 if val < 2 => Some(Self::SetLocale(val)),
            0x1000 => Some(Self::ResetToDefaults),
            0x1100 if val < 3 => Some(Self::SetIconTheme(val)),
            0x1200 if val < 32 => Some(Self::ResetSettingKey(val)),
            0x1300 => Some(Self::ToggleGitInlineBlame),
            0x1400 if val < 4 => Some(Self::SetWindowBackdrop(val)),
            0x1500 if val < 3 => Some(Self::SetRenderWhitespace(val)),
            0x1500 if val >= 0x10 && val <= 0x12 => Some(Self::SetCursorStyle(val - 0x10)),
            0x1600 if val < 8 => Some(Self::SetUiZoom(val)),
            0x1600 if val >= 0x10 && val < 0x15 => Some(Self::SetUiFontSize(val - 0x10)),
            0x1700 if val < 3 => Some(Self::SetAppearanceMode(val)),
            0x1800 if val < 6 => Some(Self::SetThemeFamily(val)),
            _ => None,
        }
    }
}

/// Registers the dedicated `settings_h3` route payload decoder.
pub(crate) fn register_settings_h3_route(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<Route<u64>, RegisterError> {
    setup.route(WorkbenchMsg::SettingsH3)
}

/// Executes one decoded `SettingsH3Action` against live workbench state and JSONC storage.
pub(super) fn reduce_settings_h3(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    if let Some(result) = settings_draft::try_reduce_action(state, raw) {
        return result;
    }
    let Some(action) = SettingsH3Action::decode(raw) else {
        return Ok(());
    };
    match action {
        SettingsH3Action::SetThemePreset(idx) => apply_theme_preset(state, idx),
        SettingsH3Action::ToggleFollowSystemTheme => toggle_follow_system(state),
        SettingsH3Action::SetFontFamilyPreset(idx) => apply_font_family(state, idx),
        SettingsH3Action::SetFontSizePreset(px) => apply_font_size(state, px),
        SettingsH3Action::ToggleFontLigatures => toggle_ligatures(state),
        SettingsH3Action::SetUiDensity(idx) => apply_density(state, idx),
        SettingsH3Action::ToggleModule(idx) => toggle_module(state, idx),
        SettingsH3Action::OpenJson => open_settings_json(state, false),
        SettingsH3Action::OpenInTab => open_settings_json(state, true),
        SettingsH3Action::ExportSettings => super::settings_h3_editor::export_settings_snapshot(state),
        SettingsH3Action::ImportSettings => import_settings_or_theme(state),
        SettingsH3Action::AbsorbCardClick => Ok(()),
        SettingsH3Action::SetRenderBackend(idx) => apply_render_backend(state, idx),
        SettingsH3Action::SetIconTheme(idx) => apply_icon_theme(state, idx),
        SettingsH3Action::ResetSettingKey(code) => reset_setting_key(state, code),
        SettingsH3Action::ToggleGitInlineBlame => toggle_git_inline_blame(state),
        SettingsH3Action::SetWindowBackdrop(idx) => crate::workbench_app::window_domain::apply_window_backdrop(state, idx),
        SettingsH3Action::SetRenderWhitespace(idx) => super::settings_h3_editor::apply_render_whitespace(state, idx),
        SettingsH3Action::SetCursorStyle(idx) => super::settings_h3_editor::apply_cursor_style(state, idx),
        SettingsH3Action::SetUiZoom(idx) => super::settings_h3_editor::apply_ui_zoom(state, idx),
        SettingsH3Action::SetUiFontSize(idx) => super::settings_h3_editor::apply_ui_font_size(state, idx),
        SettingsH3Action::SetAppearanceMode(idx) => {
            crate::workbench_app::theme::system_theme::apply_appearance_mode(state, idx)
        }
        SettingsH3Action::SetThemeFamily(idx) => {
            crate::workbench_app::theme::system_theme::apply_theme_family(state, idx)
        }
        SettingsH3Action::SetLocale(idx) => {
            let locale = if idx == 1 {
                kode_core::i18n::LocaleId::EnUs
            } else {
                kode_core::i18n::LocaleId::ZhCn
            };
            crate::workbench_app::i18n::set_app_locale(locale);
            state.shell.commit_composer.refresh_placeholder();
            if let Ok(controller) = state.controller.try_borrow() {
                state.shell.settings.lsp_status_label = controller.lsp_status_label();
            }
            state.shell.notice = None;
            Ok(())
        }
        SettingsH3Action::ResetToDefaults => {
            let file_path = state.shell.settings.file_path.clone();
            let reset = crate::workbench_app::shell_state::SettingsState {
                file_path: file_path.clone(),
                ..Default::default()
            };
            if let Some(path) = file_path.as_deref()
                && let Err(err) = reset.persist_to_file(path)
            {
                state.shell.notice = Some(err);
                return Ok(());
            }
            state.shell.settings = reset;
            if let Ok(controller) = state.controller.try_borrow() {
                state.shell.settings.lsp_status_label = controller.lsp_status_label();
            }
            state.shell.notice = Some(crate::workbench_app::i18n::tr("common-settings-reset-done"));
            Ok(())
        }
    }
}

fn toggle_git_inline_blame(state: &mut WorkbenchState) -> Result<(), String> {
    let next = !state.shell.w6.blame_visible;
    let lit = if next { "true" } else { "false" };
    state.shell.settings.apply_jsonc_update("git.inlineBlame", lit)?;
    crate::workbench_app::emit::editor::gutter_diff::set_blame_visible(state, next);
    Ok(())
}

fn reset_setting_key(state: &mut WorkbenchState, code: u8) -> Result<(), String> {
    let Some(key) = crate::workbench_app::emit::overlays::settings::provenance::resettable_key_by_code(code) else {
        return Ok(());
    };
    if state.shell.settings.reset_jsonc_key(key)? {
        state.shell.theme = state.shell.settings.theme;
        if let Ok(mut c) = controller_mut(state) {
            c.set_git_auto_refresh(state.shell.settings.git_auto_refresh);
            c.set_lsp_enabled(state.shell.settings.lsp_enabled);
            c.set_save_actions_policy(crate::workbench_app::controller::editor_ops::SaveActionsPolicy { trim_trailing_whitespace: state.shell.settings.trim_trailing_whitespace_on_save, insert_final_newline: state.shell.settings.insert_final_newline });
        }
        state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
            "settings-reset-key-done",
            &[("key", kode_core::i18n::ArgValue::Str(key))],
        ));
    }
    Ok(())
}

fn apply_icon_theme(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let Some(theme) = crate::icons::theme::IconThemeId::from_index(idx) else {
        return Ok(());
    };
    let lit = format!("\"{}\"", theme.as_str());
    state.shell.settings.apply_jsonc_update("workbench.iconTheme", &lit)?;
    state.shell.settings.v5.icon_theme = theme.as_str().to_owned();
    let label = crate::workbench_app::i18n::tr(match theme {
        crate::icons::theme::IconThemeId::Seti => "common-settings-icon-theme-seti",
        crate::icons::theme::IconThemeId::Minimal => "common-settings-icon-theme-minimal",
        crate::icons::theme::IconThemeId::Lucide => "common-settings-icon-theme-lucide",
    });
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-icon-theme-switched",
        &[("label", kode_core::i18n::ArgValue::Str(&label))],
    ));
    Ok(())
}

fn apply_render_backend(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let auto_label = crate::workbench_app::i18n::tr("common-settings-backend-auto");
    let (key, label) = match idx {
        1 => ("gpu", "GPU (D3D11)"),
        2 => ("cpu", "CPU"),
        _ => ("auto", auto_label.as_str()),
    };
    let lit = format!("\"{key}\"");
    state
        .shell
        .settings
        .apply_jsonc_update("render.backend", &lit)?;
    state.shell.settings.v5.render_backend = key.to_owned();
    state.shell.settings.v5.cli_render_backend = false;
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-backend-switched",
        &[("label", kode_core::i18n::ArgValue::Str(label))],
    ));
    Ok(())
}

fn apply_theme_preset(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let preset = KodeThemeId::ALL[idx as usize];
    let polarity = if preset.is_dark() {
        UiTheme::Dark
    } else {
        UiTheme::Light
    };
    let polarity_lit = if preset.is_dark() {
        "\"dark\""
    } else {
        "\"light\""
    };
    let id_lit = format!("\"{}\"", preset.id());
    state.shell.settings.apply_jsonc_update("workbench.colorTheme", &id_lit)?;
    state.shell.settings.apply_jsonc_update("workbench.themeId", &id_lit)?;
    state.shell.settings.apply_jsonc_update("workbench.theme", polarity_lit)?;
    state.shell.settings.v5.selected_theme_id = preset.id().to_owned();
    state.shell.settings.v5.follow_system_theme = false;
    state.shell.theme = polarity;
    state.shell.settings.theme = polarity;
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-theme-switched",
        &[("name", kode_core::i18n::ArgValue::Str(preset.display_name()))],
    ));
    Ok(())
}

fn toggle_follow_system(state: &mut WorkbenchState) -> Result<(), String> {
    let next = !state.shell.settings.v5.follow_system_theme;
    let lit = if next { "true" } else { "false" };
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.followSystemTheme", lit)?;
    state.shell.settings.v5.follow_system_theme = next;
    state.shell.notice = Some(crate::workbench_app::i18n::tr(if next {
        "common-settings-follow-sys-on"
    } else {
        "common-settings-follow-sys-off"
    }));
    Ok(())
}

fn apply_font_family(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let Some(family) = MONO_FONT_PRESETS.get(idx as usize).copied() else {
        return Ok(());
    };
    let lit = format!("\"{family}\"");
    state
        .shell
        .settings
        .apply_jsonc_update("editor.fontFamily", &lit)?;
    state.shell.settings.v5.font_config.family = family.to_owned();
    crate::workbench_app::typography::install_family(family);
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-font-switched",
        &[("family", kode_core::i18n::ArgValue::Str(family))],
    ));
    Ok(())
}

fn apply_font_size(state: &mut WorkbenchState, px: u8) -> Result<(), String> {
    let lit = px.to_string();
    state
        .shell
        .settings
        .apply_jsonc_update("editor.fontSize", &lit)?;
    state.shell.settings.font_size = px;
    state.shell.settings.v5.font_config = state
        .shell
        .settings
        .v5
        .font_config
        .clone()
        .with_size_clamped(px);
    Ok(())
}

fn toggle_ligatures(state: &mut WorkbenchState) -> Result<(), String> {
    let next = !state.shell.settings.v5.font_config.ligatures;
    let lit = if next { "true" } else { "false" };
    state
        .shell
        .settings
        .apply_jsonc_update("editor.fontLigatures", lit)?;
    state.shell.settings.v5.font_config.ligatures = next;
    Ok(())
}

fn apply_density(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let (density, slug, label_key) = match idx {
        0 => (UiDensity::Compact, "compact", "common-settings-density-compact"),
        2 => (
            UiDensity::Comfortable,
            "comfortable",
            "common-settings-density-comfortable",
        ),
        _ => (UiDensity::Default, "default", "common-settings-density-default"),
    };
    let lit = format!("\"{slug}\"");
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.density", &lit)?;
    state.shell.settings.v5.ui_density = density;
    let label = crate::workbench_app::i18n::tr(label_key);
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-density-switched",
        &[("label", kode_core::i18n::ArgValue::Str(&label))],
    ));
    Ok(())
}

fn toggle_module(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let (key, next) = {
        let m = &mut state.shell.settings.v5.modules;
        match idx {
            0 => ("modules.git", !m.git),
            1 => ("modules.terminal", !m.terminal),
            2 => ("modules.lsp", !m.lsp),
            3 => ("modules.plugins", !m.plugins),
            4 => ("modules.debug", !m.debug),
            5 => ("modules.remote", !m.remote),
            _ => ("modules.ai", !m.ai),
        }
    };
    let lit = if next { "true" } else { "false" };
    state.shell.settings.apply_jsonc_update(key, lit)?;
    let m = &mut state.shell.settings.v5.modules;
    match idx {
        0 => {
            m.git = next;
            state.shell.settings.git_auto_refresh = next;
            if let Ok(mut c) = controller_mut(state) {
                c.set_git_auto_refresh(next);
            }
        }
        1 => m.terminal = next,
        2 => {
            m.lsp = next;
            state.shell.settings.lsp_enabled = next;
            if let Ok(mut c) = controller_mut(state) {
                c.set_lsp_enabled(next);
            }
        }
        3 => m.plugins = next,
        4 => m.debug = next,
        5 => m.remote = next,
        _ => m.ai = next,
    }
    Ok(())
}

fn open_settings_json(state: &mut WorkbenchState, close_modal: bool) -> Result<(), String> {
    if close_modal {
        state.shell.settings_open = false;
    }
    let Some(path) = state.shell.settings.file_path.clone() else {
        let len = state.shell.settings.jsonc_source.len() as i64;
        state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
            "common-settings-mem-jsonc",
            &[("bytes", kode_core::i18n::ArgValue::Int(len))],
        ));
        return Ok(());
    };
    if !path.exists() {
        let _ = std::fs::write(&path, state.shell.settings.jsonc_source.as_bytes());
    }
    let path_str = path.to_string_lossy();
    let res = controller_mut(state)?.open_file(path_str.as_ref());
    match res {
        Ok(_) => {
            state.shell.settings_open = false;
            Ok(())
        }
        Err(err) => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                "common-settings-open-failed",
                &[("err", kode_core::i18n::ArgValue::Str(&err))],
            ));
            Ok(())
        }
    }
}

fn import_settings_or_theme(state: &mut WorkbenchState) -> Result<(), String> {
    let Some(path) = state.shell.settings.file_path.clone() else {
        state.shell.notice = Some(crate::workbench_app::i18n::tr("common-settings-no-dir"));
        return Ok(());
    };
    let json_path = path.with_file_name("theme.json");
    let jsonc_path = path.with_file_name("theme.jsonc");
    let theme_path = if json_path.exists() { json_path } else { jsonc_path };
    if theme_path.exists() {
        let raw = std::fs::read_to_string(&theme_path)
            .map_err(|err| format!("theme import read failed: {err}"))?;
        let mut wizard = crate::workbench_app::window_domain::ThemeImportWizardState::default();
        if wizard.preview_jsonc(Some(theme_path), &raw).is_ok() {
            let preset = if wizard.is_dark == Some(false) {
                KodeThemeId::KodeLight
            } else {
                KodeThemeId::KodeDark
            };
            let idx = KodeThemeId::ALL.iter().position(|&p| p == preset).unwrap_or(0) as u8;
            let name = wizard
                .theme_name
                .clone()
                .unwrap_or_else(|| preset.display_name().to_owned());
            let _ = apply_theme_preset(state, idx);
            state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                "common-settings-theme-imported",
                &[
                    ("name", kode_core::i18n::ArgValue::Str(&name)),
                    ("warnings", kode_core::i18n::ArgValue::Int(wizard.warning_count as i64)),
                ],
            ));
            return Ok(());
        }
        let parsed = crate::workbench_app::theme::json_import::import_custom_theme_jsonc(&raw)?;
        state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
            "common-settings-theme-imported",
            &[
                ("name", kode_core::i18n::ArgValue::Str(&parsed.name)),
                (
                    "warnings",
                    kode_core::i18n::ArgValue::Int(parsed.warnings.len() as i64),
                ),
            ],
        ));
        return Ok(());
    }
    let path_s = kode_core::format_display_path(&theme_path);
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-theme-place-hint",
        &[("path", kode_core::i18n::ArgValue::Str(&path_s))],
    ));
    Ok(())
}
