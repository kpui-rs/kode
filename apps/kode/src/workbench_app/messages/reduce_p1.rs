// @author kongweiguang
#![deny(unsafe_code)]

//! WP-P1 reducers for nine-category Settings, rich previews, and file clipboard transfers.

use super::reduce::{controller_mut, with_controller};
use super::{WorkbenchMsg, WorkbenchState};

/// Attempts to apply a WP-P1 message, returning `Ok(None)` for unrelated messages.
pub(super) fn try_reduce_p1(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<Option<WorkbenchMsg>, String> {
    match message {
        WorkbenchMsg::SettingsH3(raw) => {
            super::settings_h3::reduce_settings_h3(state, raw).map(|()| None)
        }
        WorkbenchMsg::Statusbar(msg) => {
            crate::workbench_app::emit::statusbar::actions::reduce_statusbar(state, msg)
                .map(|()| None)
        }
        WorkbenchMsg::CommitE2(msg) => {
            crate::workbench_app::emit::project::commit::actions::reduce_commit_e2(state, msg)
                .map(|()| None)
        }
        WorkbenchMsg::Feedback(msg) => super::feedback::reduce_feedback(state, msg).map(|()| None),
        msg @ (WorkbenchMsg::SettingsToggleWordWrap
        | WorkbenchMsg::SettingsToggleLineNumbers
        | WorkbenchMsg::SettingsToggleMinimap
        | WorkbenchMsg::SettingsToggleAutoSave
        | WorkbenchMsg::SettingsFontSizeDec
        | WorkbenchMsg::SettingsFontSizeInc
        | WorkbenchMsg::SettingsTabSize(_)) => reduce_editor_settings(state, msg).map(|()| None),
        msg @ (WorkbenchMsg::SettingsSetShell(_)
        | WorkbenchMsg::SettingsSetConfirmClose(_)
        | WorkbenchMsg::SettingsToggleIgnoreRules
        | WorkbenchMsg::SettingsToggleGitAutoRefresh
        | WorkbenchMsg::SettingsToggleLspEnabled
        | WorkbenchMsg::SettingsToggleWorkspaceTrust
        | WorkbenchMsg::SettingsTogglePluginsAutoActivate
        | WorkbenchMsg::SettingsClearSearch
        | WorkbenchMsg::SettingsFocusSearch) => reduce_service_settings(state, msg).map(|()| None),
        msg @ (WorkbenchMsg::ClosePreview
        | WorkbenchMsg::OpenCsvPreview
        | WorkbenchMsg::OpenHexPreview
        | WorkbenchMsg::OpenImagePreview
        | WorkbenchMsg::FileCopy
        | WorkbenchMsg::FileCut
        | WorkbenchMsg::FilePaste) => reduce_preview_or_clipboard(state, msg).map(|()| None),
        other => Ok(Some(other)),
    }
}

/// Applies appearance and editor typography preferences with comment-preserving JSONC updates.
fn reduce_editor_settings(state: &mut WorkbenchState, message: WorkbenchMsg) -> Result<(), String> {
    match message {
        WorkbenchMsg::SettingsToggleWordWrap => {
            toggle_jsonc(state, "editor.wordWrap", |s| &mut s.word_wrap)
        }
        WorkbenchMsg::SettingsToggleLineNumbers => {
            toggle_jsonc(state, "editor.lineNumbers", |s| &mut s.line_numbers)
        }
        WorkbenchMsg::SettingsToggleMinimap => {
            toggle_jsonc(state, "editor.minimap", |s| &mut s.minimap)
        }
        WorkbenchMsg::SettingsToggleAutoSave => {
            toggle_jsonc(state, "files.autoSave", |s| &mut s.auto_save)
        }
        WorkbenchMsg::SettingsFontSizeDec => {
            let next = state.shell.settings.font_size.saturating_sub(1).max(10);
            state
                .shell
                .settings
                .apply_jsonc_update("editor.fontSize", &next.to_string())?;
            state.shell.settings.font_size = next;
            Ok(())
        }
        WorkbenchMsg::SettingsFontSizeInc => {
            let next = state.shell.settings.font_size.saturating_add(1).min(24);
            state
                .shell
                .settings
                .apply_jsonc_update("editor.fontSize", &next.to_string())?;
            state.shell.settings.font_size = next;
            Ok(())
        }
        WorkbenchMsg::SettingsTabSize(size) => {
            let clamped = match size {
                2 => 2,
                8 => 8,
                _ => 4,
            };
            state
                .shell
                .settings
                .apply_jsonc_update("editor.tabSize", &clamped.to_string())?;
            state.shell.settings.tab_size = clamped;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Applies terminal, ignore rules, Git, LSP, trust, plugins, and sidebar search preferences.
fn reduce_service_settings(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::SettingsSetShell(shell) => {
            let literal = format!("\"{}\"", shell.command());
            state
                .shell
                .settings
                .apply_jsonc_update("terminal.shell", &literal)?;
            state.shell.settings.terminal_shell = shell;
            Ok(())
        }
        WorkbenchMsg::SettingsSetConfirmClose(choice) => {
            let literal = format!("\"{}\"", choice.as_str());
            state
                .shell
                .settings
                .apply_jsonc_update("terminal.confirmClose", &literal)?;
            state.shell.settings.confirm_close = choice;
            if let Ok(mut controller) = controller_mut(state) {
                controller.set_terminal_confirm_close(choice);
            }
            Ok(())
        }
        WorkbenchMsg::SettingsToggleIgnoreRules => {
            toggle_jsonc(state, "search.respectIgnoreFiles", |s| {
                &mut s.respect_ignore_rules
            })?;
            let showing_ignored = !state.shell.settings.respect_ignore_rules;
            {
                let mut controller = controller_mut(state)?;
                controller.set_ignored_files_visible(showing_ignored)?;
            }
            state.shell.show_ignored_files = showing_ignored;
            Ok(())
        }
        WorkbenchMsg::SettingsToggleGitAutoRefresh => {
            toggle_jsonc(state, "git.autoRefresh", |s| &mut s.git_auto_refresh)?;
            let next = state.shell.settings.git_auto_refresh;
            controller_mut(state)?.set_git_auto_refresh(next);
            Ok(())
        }
        WorkbenchMsg::SettingsToggleLspEnabled => {
            toggle_jsonc(state, "lsp.enabled", |s| &mut s.lsp_enabled)?;
            let next = state.shell.settings.lsp_enabled;
            let status = {
                let mut controller = controller_mut(state)?;
                controller.set_lsp_enabled(next);
                controller.lsp_status_label()
            };
            state.shell.settings.lsp_status_label = status;
            if !next {
                state
                    .lsp_bridge
                    .set_runtime_status(crate::workbench_app::lsp_bridge::LspRuntimeStatus::Idle);
                state.lsp_bridge.close_popups();
            }
            Ok(())
        }
        WorkbenchMsg::SettingsToggleWorkspaceTrust => toggle_workspace_trust(state),
        WorkbenchMsg::SettingsTogglePluginsAutoActivate => {
            toggle_jsonc(state, "plugins.autoActivate", |s| {
                &mut s.plugins_auto_activate
            })
        }
        WorkbenchMsg::SettingsClearSearch => {
            state.shell.settings.search_query.clear();
            state.shell.settings.search_focused = true;
            Ok(())
        }
        WorkbenchMsg::SettingsFocusSearch => {
            state.shell.settings.search_focused = true;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Toggles workspace trust across settings, controller, and the Wave 9 LSP bridge.
fn toggle_workspace_trust(state: &mut WorkbenchState) -> Result<(), String> {
    let next = !state.shell.settings.workspace_trusted;
    let status = {
        let mut controller = controller_mut(state)?;
        controller.set_workspace_trust(next);
        controller.lsp_status_label()
    };
    state.shell.settings.workspace_trusted = next;
    state.shell.settings.last_error = None;
    state.shell.settings.lsp_status_label = status;
    state.lsp_bridge.set_trust(if next {
        kode_core::services::WorkspaceTrust::Trusted
    } else {
        kode_core::services::WorkspaceTrust::Untrusted
    });
    Ok(())
}

/// Applies preview tab routing and Explorer file clipboard transfers.
fn reduce_preview_or_clipboard(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    match message {
        WorkbenchMsg::ClosePreview => {
            state.shell.preview_active = false;
            with_controller(state, |controller| {
                controller.clear_preview();
                Ok(())
            })
        }
        WorkbenchMsg::OpenCsvPreview => {
            with_controller(state, |controller| controller.preview_active_csv())?;
            state.shell.preview_active = true;
            state.shell.w6.close_find();
            if state.shell.active_input
                == crate::workbench_app::shell_state::ActiveInput::EditorFind
            {
                state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
            }
            Ok(())
        }
        WorkbenchMsg::OpenHexPreview => {
            with_controller(state, |controller| controller.preview_active_hex())?;
            state.shell.preview_active = true;
            state.shell.w6.close_find();
            if state.shell.active_input
                == crate::workbench_app::shell_state::ActiveInput::EditorFind
            {
                state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
            }
            Ok(())
        }
        WorkbenchMsg::OpenImagePreview => {
            with_controller(state, |controller| controller.preview_active_image())?;
            state.shell.preview_active = true;
            state.shell.w6.close_find();
            if state.shell.active_input
                == crate::workbench_app::shell_state::ActiveInput::EditorFind
            {
                state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
            }
            Ok(())
        }
        WorkbenchMsg::FileCopy => with_controller(state, |controller| {
            controller.clipboard_copy_selected();
            Ok(())
        }),
        WorkbenchMsg::FileCut => with_controller(state, |controller| {
            controller.clipboard_cut_selected();
            Ok(())
        }),
        WorkbenchMsg::FilePaste => {
            let outcome = controller_mut(state)?.clipboard_paste_active()?;
            if let Some(conflict) = outcome.conflicts.first() {
                state.shell.notice = Some(conflict.clone());
            } else if let Some(warning) = outcome.warnings.first() {
                state.shell.notice = Some(warning.clone());
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Toggles one boolean setting atomically after its JSONC edit passes trust and parse checks.
fn toggle_jsonc(
    state: &mut WorkbenchState,
    key: &str,
    field: impl FnOnce(&mut crate::workbench_app::shell_state::SettingsState) -> &mut bool,
) -> Result<(), String> {
    let settings = &mut state.shell.settings;
    let current = *field(settings);
    let next = !current;
    let literal = if next { "true" } else { "false" };
    settings.apply_jsonc_update(key, literal)?;
    // Re-borrow the same field through the validated path after updating JSONC.
    let _ = next;
    match key {
        "editor.wordWrap" => settings.word_wrap = next,
        "editor.lineNumbers" => settings.line_numbers = next,
        "editor.minimap" => settings.minimap = next,
        "files.autoSave" => settings.auto_save = next,
        "search.respectIgnoreFiles" => settings.respect_ignore_rules = next,
        "git.autoRefresh" => settings.git_auto_refresh = next,
        "lsp.enabled" => settings.lsp_enabled = next,
        "plugins.autoActivate" => settings.plugins_auto_activate = next,
        _ => {}
    }
    Ok(())
}
