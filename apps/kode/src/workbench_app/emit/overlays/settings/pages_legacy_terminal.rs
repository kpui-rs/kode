// @author kongweiguang
#![deny(unsafe_code)]

//! Legacy terminal and shortcut page helpers retained for existing integrations.

use super::super::super::common::{RenderContext, command_action};
use super::provenance::{SettingRowMeta, setting_row_with_meta};
use super::widgets::{section_card, segmented_selector, setting_row};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{ConfirmCloseChoice, TerminalShellChoice};
use kpui::prelude::{NodeKey, SlotWriter};

/// Emits the Terminal page with shell selector and confirm-close policy.
pub(super) fn emit_terminal(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-term-card"),
        |writer| {
            emit_terminal_shell_row(writer, context, parent);
            emit_terminal_close_row(writer, context, parent);
        },
    );
}

fn emit_terminal_shell_row(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    setting_row_with_meta(
        writer,
        context,
        parent.child(11),
        SettingRowMeta {
            title: &tr("common-settings-term-shell-title"),
            description: &tr("common-settings-term-shell-desc"),
            jsonc_key: "terminal.shell",
        },
        |writer| {
            let action_for = |cmd| command_action(context, cmd);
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
}

fn emit_terminal_close_row(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    setting_row_with_meta(
        writer,
        context,
        parent.child(13),
        SettingRowMeta {
            title: &tr("common-settings-term-close-title"),
            description: &tr("common-settings-term-close-desc"),
            jsonc_key: "terminal.confirmClose",
        },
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
    let keymap_conflicts = super::super::keymap_settings::conflicts_for_preset(
        context.shell.w6.keymap_preset,
        &context.shell.w6.keymap_overrides,
    );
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
            super::super::keymap_settings::emit_shortcut_rows(writer, context, parent);
            setting_row(
                writer,
                context,
                parent.child(16),
                &tr("common-settings-sc-sheet-title"),
                &tr("common-settings-sc-sheet-desc"),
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
