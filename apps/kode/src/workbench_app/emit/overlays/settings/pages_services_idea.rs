// @author kongweiguang
#![deny(unsafe_code)]

//! Git, language server, terminal, and plugin Settings pages.

use super::pages_idea::toggle;
use super::widgets::{
    SwitchState, info_row, pill_switch, section_card, segmented_selector, setting_row,
};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::shell_state::{ConfirmCloseChoice, TerminalShellChoice};
use kpui::prelude::{NodeKey, SlotWriter};

/// Exposes Git integration settings including the live repository-hook opt-in.
pub(super) fn git(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    section_card(
        writer,
        context,
        node.child(10),
        &tr("common-settings-git-card"),
        |writer| {
            toggle(
                writer,
                context,
                node.child(11),
                (
                    "common-settings-git-refresh-title",
                    "common-settings-git-refresh-desc",
                ),
                s.git_auto_refresh,
                command_action(context, Command::SettingsToggleGitAutoRefresh),
            );
            toggle(
                writer,
                context,
                node.child(12),
                (
                    "common-settings-search-ignore-title",
                    "common-settings-search-ignore-desc",
                ),
                s.respect_ignore_rules,
                command_action(context, Command::SettingsToggleIgnoreRules),
            );
            setting_row(
                writer,
                context,
                node.child(13),
                "Allow Repository Hooks",
                "Run .git/hooks scripts on commit (git.allowRepositoryHooks)",
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        node.child(14),
                        SwitchState::for_flag(s.git_allow_repository_hooks),
                        super::route(context, actions::TOGGLE_GIT_REPOSITORY_HOOKS),
                    );
                },
            );
        },
    );
}

/// Shows the actual current language-service status alongside the pending enable preference.
pub(super) fn lsp(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    section_card(
        writer,
        context,
        node.child(10),
        &tr("common-settings-lsp-card"),
        |writer| {
            toggle(
                writer,
                context,
                node.child(11),
                (
                    "common-settings-lsp-enable-title",
                    "common-settings-lsp-enable-desc",
                ),
                s.lsp_enabled,
                command_action(context, Command::SettingsToggleLspEnabled),
            );
            info_row(
                writer,
                context,
                node.child(12),
                &tr("common-settings-lsp-curr-status"),
                &context.shell.settings.lsp_status_label,
            );
            writer.text_styled(
                node.child(13),
                context.styles.text.dim,
                &tr("settings-lsp-autostart-info"),
            );
        },
    );
}

/// Sets shell and close behavior without restarting an existing terminal.
pub(super) fn terminal(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    section_card(
        writer,
        context,
        node.child(10),
        &tr("common-settings-term-card"),
        |writer| {
            setting_row(
                writer,
                context,
                node.child(11),
                &tr("common-settings-term-shell-title"),
                &tr("common-settings-term-shell-desc"),
                |writer| {
                    let options = [
                        (
                            TerminalShellChoice::Pwsh.label(),
                            s.terminal_shell == TerminalShellChoice::Pwsh,
                            command_action(context, Command::SettingsShellPwsh),
                        ),
                        (
                            TerminalShellChoice::Cmd.label(),
                            s.terminal_shell == TerminalShellChoice::Cmd,
                            command_action(context, Command::SettingsShellCmd),
                        ),
                        (
                            TerminalShellChoice::Sh.label(),
                            s.terminal_shell == TerminalShellChoice::Sh,
                            command_action(context, Command::SettingsShellSh),
                        ),
                    ];
                    segmented_selector(writer, context, node.child(12), &options);
                },
            );
            setting_row(
                writer,
                context,
                node.child(13),
                &tr("common-settings-term-close-title"),
                &tr("common-settings-term-close-desc"),
                |writer| {
                    let running = ConfirmCloseChoice::Running.label();
                    let always = ConfirmCloseChoice::Always.label();
                    let never = ConfirmCloseChoice::Never.label();
                    let options = [
                        (
                            running.as_str(),
                            s.confirm_close == ConfirmCloseChoice::Running,
                            command_action(context, Command::SettingsConfirmRunning),
                        ),
                        (
                            always.as_str(),
                            s.confirm_close == ConfirmCloseChoice::Always,
                            command_action(context, Command::SettingsConfirmAlways),
                        ),
                        (
                            never.as_str(),
                            s.confirm_close == ConfirmCloseChoice::Never,
                            command_action(context, Command::SettingsConfirmNever),
                        ),
                    ];
                    segmented_selector(writer, context, node.child(14), &options);
                },
            );
        },
    );
}

/// Combines extension activation with the real product version and license.
pub(super) fn plugins_about(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    section_card(
        writer,
        context,
        node.child(10),
        &tr("common-settings-plugins-card"),
        |writer| {
            toggle(
                writer,
                context,
                node.child(11),
                (
                    "common-settings-plugins-auto-title",
                    "common-settings-plugins-auto-desc",
                ),
                s.plugins_auto_activate,
                command_action(context, Command::SettingsTogglePluginsAutoActivate),
            );
        },
    );
    section_card(
        writer,
        context,
        node.child(20),
        &tr("settings-cat-about"),
        |writer| {
            info_row(
                writer,
                context,
                node.child(21),
                &tr("settings-version-info"),
                env!("CARGO_PKG_VERSION"),
            );
            info_row(
                writer,
                context,
                node.child(22),
                &tr("common-settings-about-lic"),
                "GPL-3.0-or-later",
            );
        },
    );
}
