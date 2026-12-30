// @author kongweiguang
#![deny(unsafe_code)]

//! Safe Windows light/dark OS preference detection and `AppearanceMode` transitions.

use crate::theme::{KodeThemeFamily, KodeThemeId};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::theme::UiTheme;

/// Three-way appearance mode exposed in Settings -> Appearance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AppearanceMode {
    System,
    Light,
    #[default]
    Dark,
}

impl AppearanceMode {
    /// Decodes a compact route index (`0 = System, 1 = Light, 2 = Dark`).
    pub(crate) const fn from_index(index: u8) -> Self {
        match index {
            0 => Self::System,
            1 => Self::Light,
            _ => Self::Dark,
        }
    }

    /// Returns the effective mode implied by `follow_system_theme` and active polarity.
    pub(crate) const fn from_flags(follow_system_theme: bool, theme: UiTheme) -> Self {
        if follow_system_theme {
            Self::System
        } else {
            match theme {
                UiTheme::Dark => Self::Dark,
                UiTheme::Light => Self::Light,
            }
        }
    }
}

/// Parses `reg.exe query ... /v AppsUseLightTheme` stdout into `Some(os_prefers_dark)`.
///
/// Windows stores `REG_DWORD 0x0` for Dark apps mode and `0x1` for Light apps mode.
pub(crate) fn parse_apps_use_light_theme(output: &str) -> Option<bool> {
    for line in output.lines() {
        if !line.contains("AppsUseLightTheme") {
            continue;
        }
        let token = line.split_whitespace().last()?;
        if let Some(hex) = token.strip_prefix("0x").or_else(|| token.strip_prefix("0X"))
            && let Ok(val) = u32::from_str_radix(hex, 16)
        {
            return Some(val == 0);
        }
        if let Ok(val) = token.parse::<u32>() {
            return Some(val == 0);
        }
    }
    None
}

/// Detects whether the OS currently prefers dark appearance without using `unsafe`.
///
/// Honors `KODE_SYSTEM_THEME=dark|light` for deterministic automation and headless tests.
pub(crate) fn detect_system_prefers_dark() -> bool {
    if let Ok(override_val) = std::env::var("KODE_SYSTEM_THEME") {
        let lower = override_val.trim().to_ascii_lowercase();
        if lower == "light" {
            return false;
        }
        if lower == "dark" {
            return true;
        }
    }
    #[cfg(test)]
    {
        true
    }
    #[cfg(not(test))]
    {
        detect_os_prefers_dark_live().unwrap_or(true)
    }
}

#[cfg(all(windows, not(test)))]
fn detect_os_prefers_dark_live() -> Option<bool> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("reg.exe")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "/v",
            "AppsUseLightTheme",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_apps_use_light_theme(&stdout)
}

#[cfg(all(not(windows), not(test)))]
fn detect_os_prefers_dark_live() -> Option<bool> {
    None
}

/// Resolves hydrated polarity and canonical theme variant while preserving the chosen family.
pub(crate) fn resolve_hydrated_theme(
    follow_system_theme: bool,
    selected_theme_id: &mut String,
    theme: &mut UiTheme,
) {
    let family = KodeThemeFamily::from_id(selected_theme_id).unwrap_or(KodeThemeFamily::Kode);
    if follow_system_theme {
        let os_dark = detect_system_prefers_dark();
        *theme = if os_dark { UiTheme::Dark } else { UiTheme::Light };
        *selected_theme_id = family.resolve(os_dark).id().to_owned();
    } else if let Some(preset) = KodeThemeId::from_id(selected_theme_id) {
        let lower = selected_theme_id.trim().to_ascii_lowercase();
        let is_bare_family = KodeThemeFamily::ALL
            .iter()
            .any(|f| f.id() == lower)
            || matches!(lower.as_str(), "idea" | "intellij");
        let resolved = if is_bare_family {
            family.resolve(*theme == UiTheme::Dark)
        } else {
            *theme = if preset.is_dark() {
                UiTheme::Dark
            } else {
                UiTheme::Light
            };
            preset
        };
        *selected_theme_id = resolved.id().to_owned();
    }
}

/// Persists `System | Light | Dark` mode directly (outside draft modal) while preserving family.
pub(crate) fn apply_appearance_mode(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let mode = AppearanceMode::from_index(idx);
    let follow = matches!(mode, AppearanceMode::System);
    let target_dark = match mode {
        AppearanceMode::System => detect_system_prefers_dark(),
        AppearanceMode::Light => false,
        AppearanceMode::Dark => true,
    };
    let family = KodeThemeFamily::from_id(&state.shell.settings.v5.selected_theme_id)
        .unwrap_or(KodeThemeFamily::Kode);
    let preset = family.resolve(target_dark);
    state.shell.settings.apply_jsonc_update(
        "workbench.followSystemTheme",
        if follow { "true" } else { "false" },
    )?;
    let id_lit = format!("\"{}\"", preset.id());
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.colorTheme", &id_lit)?;
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.themeId", &id_lit)?;
    state.shell.settings.apply_jsonc_update(
        "workbench.theme",
        if target_dark { "\"dark\"" } else { "\"light\"" },
    )?;
    state.shell.settings.v5.follow_system_theme = follow;
    state.shell.settings.v5.selected_theme_id = preset.id().to_owned();
    let polarity = if target_dark {
        UiTheme::Dark
    } else {
        UiTheme::Light
    };
    state.shell.theme = polarity;
    state.shell.settings.theme = polarity;
    Ok(())
}

/// Persists a selected theme family directly while preserving the active `AppearanceMode` polarity.
pub(crate) fn apply_theme_family(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let Some(family) = KodeThemeFamily::from_index(idx) else {
        return Ok(());
    };
    let target_dark = if state.shell.settings.v5.follow_system_theme {
        detect_system_prefers_dark()
    } else {
        state.shell.theme == UiTheme::Dark
    };
    let preset = family.resolve(target_dark);
    let id_lit = format!("\"{}\"", preset.id());
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.colorTheme", &id_lit)?;
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.themeId", &id_lit)?;
    state.shell.settings.apply_jsonc_update(
        "workbench.theme",
        if target_dark { "\"dark\"" } else { "\"light\"" },
    )?;
    state.shell.settings.v5.selected_theme_id = preset.id().to_owned();
    let polarity = if target_dark {
        UiTheme::Dark
    } else {
        UiTheme::Light
    };
    state.shell.theme = polarity;
    state.shell.settings.theme = polarity;
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-theme-switched",
        &[("name", kode_core::i18n::ArgValue::Str(family.display_name()))],
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_apps_use_light_theme_registry_output() {
        let dark_out = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\r\n    AppsUseLightTheme    REG_DWORD    0x0\r\n";
        let light_out = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\r\n    AppsUseLightTheme    REG_DWORD    0x1\r\n";
        assert_eq!(parse_apps_use_light_theme(dark_out), Some(true));
        assert_eq!(parse_apps_use_light_theme(light_out), Some(false));
        assert_eq!(parse_apps_use_light_theme("ERROR: value not found"), None);
        assert_eq!(parse_apps_use_light_theme(""), None);
    }

    #[test]
    fn appearance_mode_round_trips_flags_and_indices() {
        assert_eq!(AppearanceMode::from_index(0), AppearanceMode::System);
        assert_eq!(AppearanceMode::from_index(1), AppearanceMode::Light);
        assert_eq!(AppearanceMode::from_index(2), AppearanceMode::Dark);
        assert_eq!(AppearanceMode::from_flags(true, UiTheme::Light), AppearanceMode::System);
        assert_eq!(AppearanceMode::from_flags(false, UiTheme::Light), AppearanceMode::Light);
        assert_eq!(AppearanceMode::from_flags(false, UiTheme::Dark), AppearanceMode::Dark);
    }

    #[test]
    fn resolve_hydrated_theme_follows_os_or_selected_preset() {
        // Legacy `kode-paper` maps to Claude family -> resolves to `claude-dark` under Dark OS.
        let mut id = "kode-paper".to_owned();
        let mut polarity = UiTheme::Light;
        resolve_hydrated_theme(true, &mut id, &mut polarity);
        assert_eq!(polarity, UiTheme::Dark);
        assert_eq!(id, "claude-dark");

        // Legacy `kode-slate` maps to the minimalist dark/light family under the active OS mode.
        let mut keep_dark = "kode-slate".to_owned();
        resolve_hydrated_theme(true, &mut keep_dark, &mut polarity);
        assert_eq!(keep_dark, "zed-dark");

        // Explicit light theme without follow-system keeps Light polarity and canonical ID.
        let mut explicit_light = "kode-paper".to_owned();
        resolve_hydrated_theme(false, &mut explicit_light, &mut polarity);
        assert_eq!(polarity, UiTheme::Light);
        assert_eq!(explicit_light, "claude-light");

        // Bare family slug preserves current polarity when not following system.
        let mut bare_light = "fleet".to_owned();
        polarity = UiTheme::Light;
        resolve_hydrated_theme(false, &mut bare_light, &mut polarity);
        assert_eq!(polarity, UiTheme::Light);
        assert_eq!(bare_light, "fleet-light");
    }
}
