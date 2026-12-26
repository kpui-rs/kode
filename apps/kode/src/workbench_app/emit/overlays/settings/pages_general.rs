// @author kongweiguang
#![deny(unsafe_code)]

//! Settings pages for Appearance, Editor, Terminal, and Keyboard Shortcuts.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::widgets::{
    LockState, SwitchState, info_row, numeric_stepper, pill_switch, section_card,
    segmented_selector, setting_row,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{ConfirmCloseChoice, TerminalShellChoice};

/// Emits the Appearance page with the 2×4 pure-Kode theme swatch grid, Follow System, and density.
pub(super) fn emit_appearance(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    use crate::workbench_app::messages::settings_h3::SettingsH3Action;
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-appearance-card"),
        |writer| {
            let theme_lbl = tr("common-settings-theme-label");
            writer.text_styled(parent.child(11), context.styles.text.body, &theme_lbl);
            super::widgets::theme_thumbnail_grid_8(writer, context, parent.child(12));
            setting_row(
                writer,
                context,
                parent.child(13),
                &tr("common-settings-follow-sys-title"),
                &tr("common-settings-follow-sys-desc"),
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(14),
                        SwitchState::for_flag(
                            context.shell.settings.v5.follow_system_theme,
                            LockState::Unlocked,
                        ),
                        super::widgets::h3_action(
                            context,
                            SettingsH3Action::ToggleFollowSystemTheme,
                        ),
                    );
                },
            );
            setting_row(
                writer,
                context,
                parent.child(15),
                &tr("common-settings-minimap-title"),
                &tr("common-settings-minimap-desc"),
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(16),
                        SwitchState::for_flag(context.shell.settings.minimap, LockState::Unlocked),
                        command_action(context, Command::SettingsToggleMinimap),
                    );
                },
            );
            let density_lbl = tr("common-settings-density-label");
            writer.text_styled(parent.child(17), context.styles.text.body, &density_lbl);
            super::widgets::density_selector(writer, context, parent.child(18));
            emit_icon_theme_row(writer, context, parent);
            emit_render_backend_row(writer, context, parent);
        },
    );
}

/// Emits the pluggable file/folder vector icon theme selector (`Seti | Minimal | Lucide`).
fn emit_icon_theme_row(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    use crate::workbench_app::messages::settings_h3::SettingsH3Action;
    setting_row(
        writer,
        context,
        parent.child(21),
        &tr("common-settings-icon-theme-title"),
        &tr("common-settings-icon-theme-desc"),
        false,
        |writer| {
            let active = crate::icons::theme::IconThemeId::from_config(
                context.shell.settings.v5.icon_theme.as_str(),
            );
            let seti_lbl = tr("common-settings-icon-theme-seti");
            let minimal_lbl = tr("common-settings-icon-theme-minimal");
            let lucide_lbl = tr("common-settings-icon-theme-lucide");
            let options = [
                (
                    seti_lbl.as_str(),
                    active == crate::icons::theme::IconThemeId::Seti,
                    super::widgets::h3_action(context, SettingsH3Action::SetIconTheme(0)),
                ),
                (
                    minimal_lbl.as_str(),
                    active == crate::icons::theme::IconThemeId::Minimal,
                    super::widgets::h3_action(context, SettingsH3Action::SetIconTheme(1)),
                ),
                (
                    lucide_lbl.as_str(),
                    active == crate::icons::theme::IconThemeId::Lucide,
                    super::widgets::h3_action(context, SettingsH3Action::SetIconTheme(2)),
                ),
            ];
            segmented_selector(writer, context, parent.child(22), &options);
        },
    );
}

/// Emits the runtime-interchangeable GPU / CPU render backend selector row.
fn emit_render_backend_row(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    use crate::workbench_app::messages::settings_h3::SettingsH3Action;
    setting_row(
        writer,
        context,
        parent.child(19),
        &tr("common-settings-backend-title"),
        &tr("common-settings-backend-desc"),
        false,
        |writer| {
            let active = context.shell.settings.v5.render_backend.as_str();
            let auto_lbl = tr("common-settings-backend-auto");
            let options = [
                (
                    auto_lbl.as_str(),
                    active == "auto",
                    super::widgets::h3_action(context, SettingsH3Action::SetRenderBackend(0)),
                ),
                (
                    "GPU",
                    active == "gpu",
                    super::widgets::h3_action(context, SettingsH3Action::SetRenderBackend(1)),
                ),
                (
                    "CPU",
                    active == "cpu",
                    super::widgets::h3_action(context, SettingsH3Action::SetRenderBackend(2)),
                ),
            ];
            segmented_selector(writer, context, parent.child(20), &options);
        },
    );
}

/// Emits the Editor page with font size, tab size, word wrap, line numbers, and auto-save.
pub(super) fn emit_editor(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-editor-typo-card"),
        |writer| {
            emit_editor_typography(writer, context, parent);
            emit_editor_toggles(writer, context, parent);
        },
    );
    section_card(
        writer,
        context,
        parent.child(20),
        &tr("common-settings-editor-save-card"),
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(21),
                &tr("common-settings-autosave-title"),
                &tr("common-settings-autosave-desc"),
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(22),
                        SwitchState::for_flag(context.shell.settings.auto_save, LockState::Unlocked),
                        command_action(context, Command::SettingsToggleAutoSave),
                    );
                },
            );
        },
    );
}

/// Emits font size and tab width controls inside the Editor typography card.
fn emit_editor_typography(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let size_label = format!("{} px", settings.font_size);
    setting_row(
        writer,
        context,
        parent.child(11),
        &tr("common-settings-fontsize-title"),
        &tr("common-settings-fontsize-desc"),
        false,
        |writer| {
            numeric_stepper(
                writer,
                context,
                parent.child(12),
                &size_label,
                Command::SettingsFontSizeDec,
                Command::SettingsFontSizeInc,
            );
        },
    );
    setting_row(
        writer,
        context,
        parent.child(19),
        &tr("common-settings-ligatures-title"),
        &tr("common-settings-ligatures-desc"),
        false,
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(23),
                SwitchState::for_flag(settings.v5.font_config.ligatures, LockState::Unlocked),
                super::widgets::h3_action(
                    context,
                    crate::workbench_app::messages::settings_h3::SettingsH3Action::ToggleFontLigatures,
                ),
            );
        },
    );
    super::widgets::font_family_bar(writer, context, parent.child(24));
    setting_row(
        writer,
        context,
        parent.child(13),
        &tr("common-settings-tabsize-title"),
        &tr("common-settings-tabsize-desc"),
        false,
        |writer| {
            let options = [
                (
                    "2",
                    settings.tab_size == 2,
                    command_action(context, Command::SettingsTabSize2),
                ),
                (
                    "4",
                    settings.tab_size == 4,
                    command_action(context, Command::SettingsTabSize4),
                ),
                (
                    "8",
                    settings.tab_size == 8,
                    command_action(context, Command::SettingsTabSize8),
                ),
            ];
            segmented_selector(writer, context, parent.child(14), &options);
        },
    );
}

/// Emits word wrap and line number switches inside the Editor typography card.
fn emit_editor_toggles(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    setting_row(
        writer,
        context,
        parent.child(15),
        &tr("common-settings-wrap-title"),
        &tr("common-settings-wrap-desc"),
        false,
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(16),
                SwitchState::for_flag(settings.word_wrap, LockState::Unlocked),
                command_action(context, Command::SettingsToggleWordWrap),
            );
        },
    );
    setting_row(
        writer,
        context,
        parent.child(17),
        &tr("common-settings-linenum-title"),
        &tr("common-settings-linenum-desc"),
        false,
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(18),
                SwitchState::for_flag(settings.line_numbers, LockState::Unlocked),
                command_action(context, Command::SettingsToggleLineNumbers),
            );
        },
    );
}

/// Emits the Terminal page with trust-locked shell selector and confirm-close policy.
pub(super) fn emit_terminal(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let shell_locked = settings.is_locked("terminal.shell");
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-term-card"),
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                &tr("common-settings-term-shell-title"),
                &tr("common-settings-term-shell-desc"),
                shell_locked,
                |writer| {
                    let locked_notice = super::widgets::h3_action(
                        context,
                        crate::workbench_app::messages::settings_h3::SettingsH3Action::TrustLockedNotice,
                    );
                    let action_for = |cmd| {
                        if shell_locked {
                            locked_notice
                        } else {
                            command_action(context, cmd)
                        }
                    };
                    let options = [
                        (
                            TerminalShellChoice::Pwsh.label(),
                            settings.terminal_shell == TerminalShellChoice::Pwsh,
                            action_for(Command::SettingsShellPwsh),
                        ),
                        (
                            TerminalShellChoice::Cmd.label(),
                            settings.terminal_shell == TerminalShellChoice::Cmd,
                            action_for(Command::SettingsShellCmd),
                        ),
                        (
                            TerminalShellChoice::Sh.label(),
                            settings.terminal_shell == TerminalShellChoice::Sh,
                            action_for(Command::SettingsShellSh),
                        ),
                    ];
                    segmented_selector(writer, context, parent.child(12), &options);
                },
            );
            setting_row(
                writer,
                context,
                parent.child(13),
                &tr("common-settings-term-close-title"),
                &tr("common-settings-term-close-desc"),
                false,
                |writer| {
                    let running_lbl = ConfirmCloseChoice::Running.label();
                    let always_lbl = ConfirmCloseChoice::Always.label();
                    let never_lbl = ConfirmCloseChoice::Never.label();
                    let options = [
                        (
                            running_lbl.as_str(),
                            settings.confirm_close == ConfirmCloseChoice::Running,
                            command_action(context, Command::SettingsConfirmRunning),
                        ),
                        (
                            always_lbl.as_str(),
                            settings.confirm_close == ConfirmCloseChoice::Always,
                            command_action(context, Command::SettingsConfirmAlways),
                        ),
                        (
                            never_lbl.as_str(),
                            settings.confirm_close == ConfirmCloseChoice::Never,
                            command_action(context, Command::SettingsConfirmNever),
                        ),
                    ];
                    segmented_selector(writer, context, parent.child(14), &options);
                },
            );
        },
    );
}

/// Emits the Keyboard Shortcuts page with `IntelliJ IDEA` default preset and core bindings.
pub(super) fn emit_shortcuts(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    super::super::keymap_settings::emit_preset_summary(
        writer,
        context,
        parent.child(9),
        context.shell.w6.keymap_preset,
        context.shell.w6.keymap_override_count,
        super::super::keymap_settings::KeymapSettingsRoutes {
            select_preset: Some(context.routes.w10.select_keymap_preset),
            import_jetbrains: None,
            import_vscode: None,
            reset_overrides: Some(context.routes.w10.reset_keymap_overrides.bind(0)),
        },
    );
    let keymap_conflicts = crate::keymap::default_effective_keymap().conflicts();
    super::super::keymap_settings::emit_conflict_summary(
        writer,
        context,
        parent.child(20),
        &keymap_conflicts,
        None,
    );
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-sc-card"),
        |writer| {
            let sc = |id: &str| crate::keymap::effective_shortcut_for_command(id).unwrap_or("");
            info_row(writer, context, parent.child(11), &tr("common-settings-sc-everywhere"), sc("search.everywhere"));
            info_row(writer, context, parent.child(12), &tr("common-settings-sc-actions"), sc("quickopen.actions"));
            info_row(writer, context, parent.child(13), &tr("common-settings-sc-files"), sc("quickopen.files"));
            info_row(writer, context, parent.child(14), &tr("common-settings-sc-settings"), sc("view.settings"));
            info_row(writer, context, parent.child(15), &tr("common-settings-sc-close-tab"), sc("file.close_tab"));
            let dock_pair = format!("{} / {}", sc("view.toggle_left_dock"), sc("git.log"));
            info_row(writer, context, parent.child(18), &tr("common-settings-sc-docks"), &dock_pair);
            info_row(writer, context, parent.child(19), &tr("common-settings-sc-dismiss"), "Esc");
            setting_row(
                writer,
                context,
                parent.child(16),
                &tr("common-settings-sc-sheet-title"),
                &tr("common-settings-sc-sheet-desc"),
                false,
                |writer| {
                    let view_all = tr("common-settings-sc-view-all");
                    super::super::super::common::text_button(
                        writer,
                        parent.child(17),
                        context.styles.shell.controls.button,
                        &view_all,
                        context.styles.text.accent,
                        context.routes.w10.open_shortcuts_modal.bind(0),
                    );
                },
            );
        },
    );
}
