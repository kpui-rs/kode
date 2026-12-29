// @author kongweiguang
#![deny(unsafe_code)]

//! Git, language server, terminal, and plugin Settings pages.

use super::dropdown::{SettingsDropdownId, emit_trigger};
use super::pages_idea::toggle;
use super::widgets::{SwitchState, info_row, pill_switch, section_card, setting_row};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::{app_locale, tr};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::settings_draft as draft_actions;
use crate::workbench_app::shell_state;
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
            let is_zh = app_locale() == kode_core::i18n::LocaleId::ZhCn;
            let hooks_title = if is_zh {
                "允许运行仓库 Git 钩子"
            } else {
                "Allow Repository Hooks"
            };
            let hooks_desc = if is_zh {
                "提交时允许执行 .git/hooks 脚本（git.allowRepositoryHooks）。"
            } else {
                "Allow running .git/hooks scripts on commit (git.allowRepositoryHooks)."
            };
            setting_row(
                writer,
                context,
                node.child(13),
                hooks_title,
                hooks_desc,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        node.child(13).child(10),
                        SwitchState::for_flag(s.git_allow_repository_hooks),
                        context
                            .routes
                            .settings_h3
                            .bind(draft_actions::TOGGLE_GIT_REPOSITORY_HOOKS),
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
                    emit_trigger(
                        writer,
                        context,
                        node.child(12),
                        SettingsDropdownId::TerminalShell,
                        s.terminal_shell.label(),
                        &tr("common-settings-term-shell-title"),
                    );
                },
            );
            setting_row(
                writer,
                context,
                node.child(13),
                &tr("common-settings-term-close-title"),
                &tr("common-settings-term-close-desc"),
                |writer| {
                    let current = s.confirm_close.label();
                    let _ = shell_state::ConfirmCloseChoice::Running;
                    emit_trigger(
                        writer,
                        context,
                        node.child(14),
                        SettingsDropdownId::TerminalCloseConfirm,
                        &current,
                        &tr("common-settings-term-close-title"),
                    );
                },
            );
        },
    );
}

/// Emits the About page with real product version, UI engine, and license metadata.
///
/// The frozen plugin host no longer exposes placeholder controls here: `plugins.autoActivate`
/// remains readable from JSONC for compatibility but is intentionally not surfaced.
pub(super) fn plugins_about(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let settings = context.shell.settings.settings_view();
    section_card(
        writer,
        context,
        node.child(20),
        &tr("common-settings-about-card"),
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
            info_row(
                writer,
                context,
                node.child(23),
                &tr("common-settings-about-ui"),
                "KPUI (Apache-2.0)",
            );
            info_row(
                writer,
                context,
                node.child(24),
                &tr("common-settings-about-cfg"),
                &tr("common-settings-about-cfg-val"),
            );
            let fallback = tr("common-settings-about-unmodified");
            let key_label = settings.last_updated_key.as_deref().unwrap_or(&fallback);
            info_row(
                writer,
                context,
                node.child(25),
                &tr("common-settings-about-last-write"),
                key_label,
            );
        },
    );
}
