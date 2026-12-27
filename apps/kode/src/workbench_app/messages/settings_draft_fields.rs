// @author kongweiguang
#![deny(unsafe_code)]

//! Maps existing Settings controls to isolated draft edits.

use super::SettingsH3Action;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::SettingsState;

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
        WorkbenchMsg::SettingsToggleMinimap => {
            Some(("editor.minimap", (!current.minimap).to_string()))
        }
        WorkbenchMsg::SettingsToggleAutoSave => {
            Some(("files.autoSave", (!current.auto_save).to_string()))
        }
        WorkbenchMsg::SettingsFontSizeDec => Some((
            "editor.fontSize",
            current.font_size.saturating_sub(1).max(10).to_string(),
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
        edit(&mut state.shell.settings, key, &value);
    }
}

/// Defers extended settings actions while allowing a reversible theme preview.
pub(super) fn edit_h3(state: &mut WorkbenchState, action: SettingsH3Action) {
    let current = state.shell.settings.settings_view().clone_without_session();
    let pair = match action {
        SettingsH3Action::SetThemePreset(index) => {
            preview_theme(state, index);
            return;
        }
        SettingsH3Action::ToggleFollowSystemTheme => Some((
            "workbench.followSystemTheme",
            (!current.v5.follow_system_theme).to_string(),
        )),
        SettingsH3Action::SetFontSizePreset(px) => Some(("editor.fontSize", px.to_string())),
        SettingsH3Action::ToggleFontLigatures => Some((
            "editor.fontLigatures",
            (!current.v5.font_config.ligatures).to_string(),
        )),
        SettingsH3Action::SetRenderBackend(index) => Some((
            "render.backend",
            format!(
                "\"{}\"",
                ["auto", "gpu", "cpu"]
                    .get(index as usize)
                    .unwrap_or(&"auto")
            ),
        )),
        SettingsH3Action::SetLocale(index) => Some((
            "workbench.locale",
            if index == 1 { "\"en-US\"" } else { "\"zh-CN\"" }.to_owned(),
        )),
        SettingsH3Action::SetIconTheme(index) => Some((
            "workbench.iconTheme",
            format!(
                "\"{}\"",
                ["seti", "minimal", "lucide"]
                    .get(index as usize)
                    .unwrap_or(&"seti")
            ),
        )),
        SettingsH3Action::SetRenderWhitespace(index) => Some((
            "editor.renderWhitespace",
            format!(
                "\"{}\"",
                ["none", "selection", "all"]
                    .get(index as usize)
                    .unwrap_or(&"selection")
            ),
        )),
        SettingsH3Action::SetCursorStyle(index) => Some((
            "editor.cursorStyle",
            format!(
                "\"{}\"",
                ["line", "block", "underline"]
                    .get(index as usize)
                    .unwrap_or(&"line")
            ),
        )),
        _ => None,
    };
    if let Some((key, value)) = pair {
        edit(&mut state.shell.settings, key, &value);
    }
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
pub(super) fn edit(settings: &mut SettingsState, key: &str, literal: &str) {
    if let Some(session) = settings.draft_session.as_mut()
        && let Err(error) = session.edit(key, literal)
    {
        session.error = Some(error);
    }
}
