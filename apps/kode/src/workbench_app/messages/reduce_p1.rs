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
    if state.shell.settings_open
        && matches!(
            &message,
            WorkbenchMsg::SettingsToggleWordWrap
                | WorkbenchMsg::SettingsToggleLineNumbers
                | WorkbenchMsg::SettingsToggleAutoSave
                | WorkbenchMsg::SettingsFontSizeDec
                | WorkbenchMsg::SettingsFontSizeInc
                | WorkbenchMsg::SettingsTabSize(_)
                | WorkbenchMsg::SettingsSetShell(_)
                | WorkbenchMsg::SettingsSetConfirmClose(_)
                | WorkbenchMsg::SettingsToggleIgnoreRules
                | WorkbenchMsg::SettingsToggleGitAutoRefresh
                | WorkbenchMsg::SettingsToggleLspEnabled
                | WorkbenchMsg::SettingsTogglePluginsAutoActivate
        )
    {
        super::settings_h3::settings_draft::reduce_field(state, message);
        return Ok(None);
    }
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
        | WorkbenchMsg::SettingsToggleAutoSave
        | WorkbenchMsg::SettingsFontSizeDec
        | WorkbenchMsg::SettingsFontSizeInc
        | WorkbenchMsg::SettingsTabSize(_)) => reduce_editor_settings(state, msg).map(|()| None),
        msg @ (WorkbenchMsg::SettingsSetShell(_)
        | WorkbenchMsg::SettingsSetConfirmClose(_)
        | WorkbenchMsg::SettingsToggleIgnoreRules
        | WorkbenchMsg::SettingsToggleGitAutoRefresh
        | WorkbenchMsg::SettingsToggleLspEnabled
        | WorkbenchMsg::SettingsTogglePluginsAutoActivate
        | WorkbenchMsg::SettingsClearSearch
        | WorkbenchMsg::SettingsFocusSearch) => reduce_service_settings(state, msg).map(|()| None),
        msg @ (WorkbenchMsg::ClosePreview
        | WorkbenchMsg::TabHistoryBack
        | WorkbenchMsg::TabHistoryForward
        | WorkbenchMsg::PreviewModeSet(_)
        | WorkbenchMsg::ImageFitReset
        | WorkbenchMsg::OpenActiveAsHex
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
            toggle_word_wrap_with_notice(state)
        }
        WorkbenchMsg::SettingsToggleLineNumbers => {
            toggle_jsonc(state, "editor.lineNumbers", |s| &mut s.line_numbers)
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

/// Applies terminal, ignore rules, Git, LSP, plugins, and sidebar search preferences.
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
        WorkbenchMsg::SettingsTogglePluginsAutoActivate => {
            toggle_jsonc(state, "plugins.autoActivate", |s| {
                &mut s.plugins_auto_activate
            })
        }
        WorkbenchMsg::SettingsClearSearch => {
            state.shell.settings.search_query.clear();
            state.shell.settings.search_select_all = false;
            state.shell.settings.search_focused = true;
            state.shell.settings.keymap_filter.blur();
            Ok(())
        }
        WorkbenchMsg::SettingsFocusSearch => {
            state.shell.settings.search_focused = true;
            state.shell.settings.keymap_filter.blur();
            Ok(())
        }
        _ => Ok(()),
    }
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
        WorkbenchMsg::TabHistoryBack => navigate_tab_history(state, true),
        WorkbenchMsg::TabHistoryForward => navigate_tab_history(state, false),
        WorkbenchMsg::PreviewModeSet(mode) => set_preview_mode(state, mode),
        WorkbenchMsg::ImageFitReset => with_controller(state, |c| {
            c.reset_preview_image_fit();
            Ok(())
        }),
        WorkbenchMsg::OpenActiveAsHex => {
            with_controller(state, |c| c.open_preview_source_as_hex())?;
            state.shell.preview_active = true;
            Ok(())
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

fn navigate_tab_history(state: &mut WorkbenchState, back: bool) -> Result<(), String> {
    let _ = crate::workbench_app::input::tabs::nav::navigate_unified_history(state, !back);
    Ok(())
}

fn set_preview_mode(
    state: &mut WorkbenchState,
    mode: crate::workbench_app::tabs_state::PreviewMode,
) -> Result<(), String> {
    use crate::workbench_app::tabs_state::PreviewMode;
    if let Some(view_raw) = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_view_id().map(kode_core::services::ViewId::raw))
    {
        state.shell.w6.tabs_ui.set_preview_mode(view_raw, mode);
    }
    match mode {
        PreviewMode::Source => state.shell.preview_active = false,
        PreviewMode::Split => {
            with_controller(state, |c| c.preview_active_markdown())?;
            state.shell.preview_active = false;
        }
        PreviewMode::Preview => {
            with_controller(state, |c| c.preview_active_markdown())?;
            state.shell.preview_active = true;
        }
    }
    Ok(())
}

/// Toggles `editor.wordWrap`, persists it in JSONC, and pushes a subtle `Info` toast.
///
/// Shared by `Alt+Z` and the Command Palette so both entry points update settings and notify
/// identically; `ImpactSnapshot::word_wrap` delta automatically invalidates `REGION_EDITOR`.
pub(crate) fn toggle_word_wrap_with_notice(state: &mut WorkbenchState) -> Result<(), String> {
    toggle_jsonc(state, "editor.wordWrap", |s| &mut s.word_wrap)?;
    let key = if state.shell.settings.word_wrap {
        "editor-word-wrap-on"
    } else {
        "editor-word-wrap-off"
    };
    let msg = crate::workbench_app::i18n::tr(key);
    state.shell.notifications.push_bridged_notice(
        crate::workbench_app::services::notifications::ToastSeverity::Info,
        &msg,
        "Editor",
        super::feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(msg);
    Ok(())
}

/// Toggles one boolean setting atomically after its JSONC edit succeeds.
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
        "files.autoSave" => settings.auto_save = next,
        "search.respectIgnoreFiles" => settings.respect_ignore_rules = next,
        "git.autoRefresh" => settings.git_auto_refresh = next,
        "lsp.enabled" => settings.lsp_enabled = next,
        "plugins.autoActivate" => settings.plugins_auto_activate = next,
        _ => {}
    }
    Ok(())
}

/// Applies staged startup settings once and auto-starts Terminal when visible in a live window.
///
/// Gating auto-start on `state.window_id.is_defined()` keeps headless unit tests fast and free of
/// stray ConPTY processes while real desktop windows show an immediately active shell session.
pub(super) fn hydrate_startup_settings(state: &mut WorkbenchState) {
    let loaded = state
        .controller
        .try_borrow_mut()
        .ok()
        .and_then(|mut controller| {
            let settings = controller.take_startup_settings()?;
            let lsp_status = controller.lsp_status_label();
            Some((settings, lsp_status))
        });
    if let Some((mut settings, lsp_status)) = loaded {
        settings.lsp_status_label = lsp_status;
        let explorer_opts = crate::workbench_app::emit::project::explorer::view_options::ExplorerViewOptions {
            sort_mode: settings.explorer_sort_by,
            show_dotfiles: state.shell.w6.explorer_view_options.show_dotfiles,
            folders_first: settings.explorer_folders_first,
        };
        state.shell.w6.explorer_view_options = explorer_opts;
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            c.set_explorer_view_options(explorer_opts);
            c.set_save_actions_policy(
                crate::workbench_app::controller::editor_ops::SaveActionsPolicy {
                    trim_trailing_whitespace: settings.trim_trailing_whitespace_on_save,
                    insert_final_newline: settings.insert_final_newline,
                },
            );
        }
        state.shell.theme = settings.theme;
        state.shell.show_ignored_files = !settings.respect_ignore_rules;
        state.shell.settings = settings;
        super::settings_h3::settings_draft::keymap::hydrate_applied(state);
        if crate::workbench_app::startup_view::apply_startup_view_if_configured(state)
            && let Ok(mut c) = state.controller.try_borrow_mut()
        {
            c.mark_entry_file_opened();
        }
        if state.window_id.is_defined()
            && state
                .shell
                .is_active(crate::workbench_app::shell_state::PanelId::Terminal)
        {
            let command = state.shell.settings.terminal_shell.command();
            crate::workbench_app::sync_terminal_geometry_for_state(state);
            let _ = with_controller(state, |c| c.ensure_default_terminal(command));
        }
    }
}
