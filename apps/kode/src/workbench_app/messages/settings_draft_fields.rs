// @author kongweiguang
#![deny(unsafe_code)]

//! Maps existing Settings controls to isolated draft edits.

use super::SettingsH3Action;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::SettingsState;
use kode_core::workbench::MONO_FONT_PRESETS;

/// Prefix marking `font_size_saved_query` as owned by the custom font-family input.
pub(crate) const CUSTOM_FONT_SAVED_PREFIX: &str = "\x1eFONT:";
/// Toggle action route payload for `editor.trimTrailingWhitespaceOnSave`.
pub(crate) const TOGGLE_TRIM_TRAILING_WHITESPACE_ON_SAVE: u64 = 0x200A;
/// Toggle action route payload for `editor.insertFinalNewline`.
pub(crate) const TOGGLE_INSERT_FINAL_NEWLINE: u64 = 0x200B;

/// Handles save-time editor boolean toggles routed through the Settings draft session.
pub(super) fn try_reduce_editor_toggle(state: &mut WorkbenchState, raw: u64) -> bool {
    match raw {
        TOGGLE_TRIM_TRAILING_WHITESPACE_ON_SAVE => {
            let next = !state
                .shell
                .settings
                .settings_view()
                .trim_trailing_whitespace_on_save;
            edit(
                &mut state.shell.settings,
                "editor.trimTrailingWhitespaceOnSave",
                &next.to_string(),
            );
            true
        }
        TOGGLE_INSERT_FINAL_NEWLINE => {
            let next = !state.shell.settings.settings_view().insert_final_newline;
            edit(
                &mut state.shell.settings,
                "editor.insertFinalNewline",
                &next.to_string(),
            );
            true
        }
        _ => false,
    }
}

/// Returns true while the Custom editor font-family input borrows `search_query`.
#[must_use]
pub(crate) fn is_custom_font_editing(settings: &SettingsState) -> bool {
    settings.font_size_editing
        && settings
            .font_size_saved_query
            .starts_with(CUSTOM_FONT_SAVED_PREFIX)
}

/// Enters inline Custom font-family editing without writing a fake placeholder family.
pub(crate) fn enter_custom_font_input(settings: &mut SettingsState) {
    if is_custom_font_editing(settings) {
        return;
    }
    let saved = if settings.font_size_editing {
        std::mem::take(&mut settings.font_size_saved_query)
    } else {
        std::mem::take(&mut settings.search_query)
    };
    let clean_saved = saved
        .strip_prefix(CUSTOM_FONT_SAVED_PREFIX)
        .unwrap_or(&saved)
        .to_owned();
    let current = settings.settings_view().v5.font_config.clone();
    let prefill = if current.is_builtin_family() {
        String::new()
    } else {
        current.family
    };
    settings.font_size_saved_query = format!("{CUSTOM_FONT_SAVED_PREFIX}{clean_saved}");
    settings.search_query = prefill;
    settings.font_size_editing = true;
    settings.font_size_show_range = false;
    settings.search_focused = true;
}

/// Commits any non-numeric inline Settings text field borrowing `search_query`.
pub(super) fn try_blur_aux_text_field(state: &mut WorkbenchState) -> bool {
    if is_custom_font_editing(&state.shell.settings) {
        blur_custom_font_input(&mut state.shell.settings);
        return true;
    }
    crate::workbench_app::messages::settings_draft_plugins::blur_plugin_setting_input(state)
}

/// Commits an in-progress custom font-family edit to the draft and live preview typography.
pub(crate) fn blur_custom_font_input(settings: &mut SettingsState) {
    if !is_custom_font_editing(settings) {
        return;
    }
    let typed = settings.search_query.trim().to_owned();
    let saved = std::mem::take(&mut settings.font_size_saved_query);
    let restored = saved
        .strip_prefix(CUSTOM_FONT_SAVED_PREFIX)
        .unwrap_or("")
        .to_owned();
    settings.search_query = restored;
    settings.font_size_editing = false;
    settings.search_focused = false;
    if !typed.is_empty() && !typed.eq_ignore_ascii_case("Custom Mono") {
        let escaped = typed.replace('\\', "\\\\").replace('"', "\\\"");
        edit(settings, "editor.fontFamily", &format!("\"{escaped}\""));
        crate::workbench_app::typography::install_family(&typed);
    }
}

/// Result of parsing a numeric settings text field while the user is still editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumericFieldInput {
    /// The field is temporarily empty and must keep the last applied value.
    Empty,
    /// A usable value inside the supported range.
    Value(u8),
    /// A parsed value outside the supported range; the caller shows the range hint.
    OutOfRange,
}

/// Parses the editor font-size text field so empty input never resets the value.
///
/// Empty text is treated as a transient editing state, while out-of-range numbers surface the
/// hint instead of being silently clamped, matching the draft-not-applied settings contract.
pub(crate) fn parse_font_size_field(raw: &str) -> NumericFieldInput {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return NumericFieldInput::Empty;
    }
    match trimmed.parse::<u16>() {
        Ok(px)
            if (u16::from(kode_core::workbench::FONT_SIZE_MIN_PX)
                ..=u16::from(kode_core::workbench::FONT_SIZE_MAX_PX))
                .contains(&px) =>
        {
            NumericFieldInput::Value(px as u8)
        }
        Ok(_) | Err(_) => NumericFieldInput::OutOfRange,
    }
}

/// Routes a legacy light/dark action through the same reversible theme preview.
pub(crate) fn preview_polarity(
    state: &mut WorkbenchState,
    theme: crate::workbench_app::theme::UiTheme,
) {
    if let Some(index) = crate::theme::KodeThemeId::ALL
        .iter()
        .position(|preset| *preset == theme.preset())
    {
        edit_h3(state, SettingsH3Action::SetThemePreset(index as u8));
    }
}

/// Turns each legacy form control into a typed in-memory JSONC edit.
pub(crate) fn reduce_field(state: &mut WorkbenchState, message: WorkbenchMsg) {
    let current = state.shell.settings.settings_view().clone_without_session();
    let pair = match message {
        WorkbenchMsg::SettingsToggleWordWrap => {
            Some(("editor.wordWrap", (!current.word_wrap).to_string()))
        }
        WorkbenchMsg::SettingsToggleLineNumbers => {
            Some(("editor.lineNumbers", (!current.line_numbers).to_string()))
        }
        WorkbenchMsg::SettingsToggleAutoSave => {
            Some(("files.autoSave", (!current.auto_save).to_string()))
        }
        WorkbenchMsg::SettingsFontSizeDec => Some((
            "editor.fontSize",
            current
                .font_size
                .saturating_sub(1)
                .max(kode_core::workbench::FONT_SIZE_MIN_PX)
                .to_string(),
        )),
        WorkbenchMsg::SettingsFontSizeInc => Some((
            "editor.fontSize",
            current.font_size.saturating_add(1).min(24).to_string(),
        )),
        WorkbenchMsg::SettingsTabSize(size) => Some((
            "editor.tabSize",
            match size {
                2 | 8 => size,
                _ => 4,
            }
            .to_string(),
        )),
        WorkbenchMsg::SettingsSetShell(shell) => {
            Some(("terminal.shell", format!("\"{}\"", shell.command())))
        }
        WorkbenchMsg::SettingsSetConfirmClose(choice) => {
            Some(("terminal.confirmClose", format!("\"{}\"", choice.as_str())))
        }
        WorkbenchMsg::SettingsToggleIgnoreRules => Some((
            "search.respectIgnoreFiles",
            (!current.respect_ignore_rules).to_string(),
        )),
        WorkbenchMsg::SettingsToggleGitAutoRefresh => {
            Some(("git.autoRefresh", (!current.git_auto_refresh).to_string()))
        }
        WorkbenchMsg::SettingsToggleLspEnabled => {
            Some(("lsp.enabled", (!current.lsp_enabled).to_string()))
        }
        WorkbenchMsg::SettingsTogglePluginsAutoActivate => Some((
            "plugins.autoActivate",
            (!current.plugins_auto_activate).to_string(),
        )),
        _ => None,
    };
    if let Some((key, value)) = pair {
        state.shell.settings.open_dropdown = None;
        edit(&mut state.shell.settings, key, &value);
        if key == "lsp.enabled" && value == "true" {
            super::lsp_actions::trigger_catalog_probes_if_needed(state);
        }
    }
}

/// Defers extended settings actions while allowing a reversible theme preview.
pub(super) fn edit_h3(state: &mut WorkbenchState, action: SettingsH3Action) {
    if let SettingsH3Action::SetThemePreset(index) = action {
        preview_theme(state, index);
        return;
    }
    if let SettingsH3Action::SetThemeFamily(index) = action {
        preview_theme_family(state, index);
        return;
    }
    if let SettingsH3Action::SetAppearanceMode(index) = action {
        preview_appearance_mode(state, index);
        return;
    }
    if let SettingsH3Action::SetLocale(index) = action {
        let locale = if index == 1 {
            kode_core::i18n::LocaleId::EnUs
        } else {
            kode_core::i18n::LocaleId::ZhCn
        };
        crate::workbench_app::i18n::set_app_locale(locale);
        state.shell.commit_composer.refresh_placeholder();
    }
    let current = state.shell.settings.settings_view().clone_without_session();
    if let Some((key, value)) = h3_jsonc_pair(&current, action) {
        state.shell.settings.open_dropdown = None;
        edit(&mut state.shell.settings, key, &value);
    }
}

/// Maps non-theme `SettingsH3Action` variants to `(jsonc_key, json_literal)` pairs.
fn h3_jsonc_pair(current: &SettingsState, action: SettingsH3Action) -> Option<(&'static str, String)> {
    let pick = |choices: &[&str], idx: u8, fallback: &str| {
        format!("\"{}\"", choices.get(idx as usize).unwrap_or(&fallback))
    };
    match action {
        SettingsH3Action::ToggleFollowSystemTheme => Some((
            "workbench.followSystemTheme",
            (!current.v5.follow_system_theme).to_string(),
        )),
        SettingsH3Action::SetFontSizePreset(px) => Some(("editor.fontSize", px.to_string())),
        SettingsH3Action::ToggleFontLigatures => Some((
            "editor.fontLigatures",
            (!current.v5.font_config.ligatures).to_string(),
        )),
        SettingsH3Action::SetFontFamilyPreset(index) => {
            if let Some(family) = MONO_FONT_PRESETS.get(index as usize).copied() {
                crate::workbench_app::typography::install_family(family);
                Some(("editor.fontFamily", format!("\"{family}\"")))
            } else {
                None
            }
        }
        SettingsH3Action::SetRenderBackend(i) => Some(("render.backend", pick(&["auto", "gpu", "cpu"], i, "auto"))),
        SettingsH3Action::SetLocale(i) => Some(("workbench.locale", if i == 1 { "\"en-US\"" } else { "\"zh-CN\"" }.to_owned())),
        SettingsH3Action::SetIconTheme(i) => Some(("workbench.iconTheme", pick(&["seti", "minimal", "lucide"], i, "seti"))),
        SettingsH3Action::SetRenderWhitespace(i) => Some(("editor.renderWhitespace", pick(&["none", "selection", "all"], i, "selection"))),
        SettingsH3Action::SetCursorStyle(i) => Some(("editor.cursorStyle", pick(&["line", "block", "underline"], i, "line"))),
        SettingsH3Action::SetUiZoom(index) => {
            let pct = crate::workbench_app::chrome::tokens::EXTENDED_UI_ZOOM_PRESETS
                .get(index as usize)
                .copied()
                .unwrap_or(100);
            Some(("workbench.uiScale", pct.to_string()))
        }
        SettingsH3Action::SetUiFontSize(index) => {
            let px = crate::workbench_app::shell_state::UI_FONT_SIZE_PRESETS
                .get(index as usize)
                .copied()
                .unwrap_or(crate::workbench_app::shell_state::DEFAULT_UI_FONT_SIZE_PX);
            Some(("workbench.uiFontSize", px.to_string()))
        }
        _ => None,
    }
}

/// Applies `System | Light | Dark` as a reversible draft edit while preserving theme family.
fn preview_appearance_mode(state: &mut WorkbenchState, index: u8) {
    let mode = crate::workbench_app::theme::system_theme::AppearanceMode::from_index(index);
    let follow = matches!(mode, crate::workbench_app::theme::system_theme::AppearanceMode::System);
    let target_dark = match mode {
        crate::workbench_app::theme::system_theme::AppearanceMode::System => {
            crate::workbench_app::theme::system_theme::detect_system_prefers_dark()
        }
        crate::workbench_app::theme::system_theme::AppearanceMode::Light => false,
        crate::workbench_app::theme::system_theme::AppearanceMode::Dark => true,
    };
    let family = crate::theme::KodeThemeFamily::from_id(
        &state.shell.settings.settings_view().v5.selected_theme_id,
    )
    .unwrap_or_default();
    let preset = family.resolve(target_dark);
    let id = format!("\"{}\"", preset.id());
    edit(
        &mut state.shell.settings,
        "workbench.followSystemTheme",
        if follow { "true" } else { "false" },
    );
    edit(&mut state.shell.settings, "workbench.colorTheme", &id);
    edit(&mut state.shell.settings, "workbench.themeId", &id);
    edit(
        &mut state.shell.settings,
        "workbench.theme",
        if target_dark { "\"dark\"" } else { "\"light\"" },
    );
    if let Some(session) = state.shell.settings.draft_session.as_mut() {
        session.preview_theme();
        if let Some(preview) = &session.live_preview_override {
            state.shell.theme = preview.theme;
            state.shell.settings.theme = preview.theme;
            state
                .shell
                .settings
                .v5
                .selected_theme_id
                .clone_from(&preview.preset);
            state.shell.settings.v5.follow_system_theme = follow;
        }
    }
}

/// Switches theme family orthogonally while preserving the active `AppearanceMode` polarity.
fn preview_theme_family(state: &mut WorkbenchState, index: u8) {
    let Some(family) = crate::theme::KodeThemeFamily::from_index(index) else {
        return;
    };
    let view = state.shell.settings.settings_view();
    let target_dark = if view.v5.follow_system_theme {
        crate::workbench_app::theme::system_theme::detect_system_prefers_dark()
    } else {
        view.theme == crate::workbench_app::theme::UiTheme::Dark
    };
    let preset = family.resolve(target_dark);
    let id = format!("\"{}\"", preset.id());
    edit(&mut state.shell.settings, "workbench.colorTheme", &id);
    edit(&mut state.shell.settings, "workbench.themeId", &id);
    edit(
        &mut state.shell.settings,
        "workbench.theme",
        if target_dark { "\"dark\"" } else { "\"light\"" },
    );
    if let Some(session) = state.shell.settings.draft_session.as_mut() {
        session.preview_theme();
        if let Some(preview) = &session.live_preview_override {
            state.shell.theme = preview.theme;
            state.shell.settings.theme = preview.theme;
            state
                .shell
                .settings
                .v5
                .selected_theme_id
                .clone_from(&preview.preset);
        }
    }
    state.shell.settings.open_dropdown = None;
}

/// Updates only the revocable palette fields while retaining the applied snapshot.
fn preview_theme(state: &mut WorkbenchState, index: u8) {
    let Some(preset) = crate::theme::KodeThemeId::ALL.get(index as usize).copied() else {
        return;
    };
    let id = format!("\"{}\"", preset.id());
    edit(&mut state.shell.settings, "workbench.colorTheme", &id);
    edit(&mut state.shell.settings, "workbench.themeId", &id);
    let polarity = if preset.is_dark() {
        "\"dark\""
    } else {
        "\"light\""
    };
    edit(&mut state.shell.settings, "workbench.theme", polarity);
    if let Some(session) = state.shell.settings.draft_session.as_mut() {
        session.preview_theme();
        if let Some(preview) = &session.live_preview_override {
            state.shell.theme = preview.theme;
            state.shell.settings.theme = preview.theme;
            state
                .shell
                .settings
                .v5
                .selected_theme_id
                .clone_from(&preview.preset);
        }
    }
}

/// Converts edit errors into persistent inline feedback rather than transaction rollback.
pub(crate) fn edit(settings: &mut SettingsState, key: &str, literal: &str) {
    if let Some(session) = settings.draft_session.as_mut()
        && let Err(error) = session.edit(key, literal)
    {
        session.error = Some(error);
    }
}
