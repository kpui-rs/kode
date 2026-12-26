// @author kongweiguang
#![deny(unsafe_code)]

//! Settings pages for Search, Git, LSP, Trusted Extensions, and About.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::widgets::{
    LockState, SwitchState, info_row, pill_switch, section_card, setting_row, trust_badge,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

/// Emits the Search page controlling `.gitignore` / ignore-file traversal rules.
pub(super) fn emit_search(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-search-card"),
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                &tr("common-settings-search-ignore-title"),
                &tr("common-settings-search-ignore-desc"),
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(12),
                        SwitchState::for_flag(
                            context.shell.settings.respect_ignore_rules,
                            LockState::Unlocked,
                        ),
                        command_action(context, Command::SettingsToggleIgnoreRules),
                    );
                },
            );
        },
    );
}

/// Emits the Git page with auto-refresh and explicit trust-gated hook status.
pub(super) fn emit_git(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    section_card(writer, context, parent.child(10), &tr("common-settings-git-card"), |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            &tr("common-settings-git-refresh-title"),
            &tr("common-settings-git-refresh-desc"),
            false,
            |writer| {
                pill_switch(
                    writer,
                    context,
                    parent.child(12),
                    SwitchState::for_flag(settings.git_auto_refresh, LockState::Unlocked),
                    command_action(context, Command::SettingsToggleGitAutoRefresh),
                );
            },
        );
        setting_row(
            writer,
            context,
            parent.child(15),
            &tr("settings-git-blame-title"),
            &tr("settings-git-blame-desc"),
            false,
            |writer| {
                pill_switch(
                    writer,
                    context,
                    parent.child(16),
                    SwitchState::for_flag(context.shell.w6.blame_visible, LockState::Unlocked),
                    super::widgets::h3_action(
                        context,
                        crate::workbench_app::messages::settings_h3::SettingsH3Action::ToggleGitInlineBlame,
                    ),
                );
            },
        );
        setting_row(
            writer,
            context,
            parent.child(13),
            &tr("common-settings-git-hooks-title"),
            &tr("common-settings-git-hooks-desc"),
            settings.is_locked("git.hooks"),
            |writer| {
                trust_badge(
                    writer,
                    context,
                    parent.child(14),
                    settings.is_locked("git.hooks"),
                );
            },
        );
    });
}

/// Emits the LSP page with trust-gated server controls and live lifecycle status.
pub(super) fn emit_lsp(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let locked = settings.is_locked("lsp.enabled");
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-lsp-card"),
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                &tr("common-settings-lsp-enable-title"),
                &tr("common-settings-lsp-enable-desc"),
                locked,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(12),
                        SwitchState::for_flag(settings.lsp_enabled, LockState::from_flag(locked)),
                        command_action(context, Command::SettingsToggleLspEnabled),
                    );
                },
            );
            setting_row(
                writer,
                context,
                parent.child(13),
                &tr("common-settings-lsp-trust-title"),
                &tr("common-settings-lsp-trust-desc"),
                !settings.workspace_trusted,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(14),
                        SwitchState::for_flag(settings.workspace_trusted, LockState::Unlocked),
                        command_action(context, Command::SettingsToggleWorkspaceTrust),
                    );
                },
            );
            info_row(
                writer,
                context,
                parent.child(15),
                &tr("common-settings-lsp-curr-status"),
                &settings.lsp_status_label,
            );
        },
    );
}

/// Emits the Plugins page labeled honestly as Trusted Extensions with enforced quota specs.
pub(super) fn emit_plugins(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let locked = settings.is_locked("plugins.autoActivate");
    section_card(
        writer,
        context,
        parent.child(10),
        &tr("common-settings-plugins-card"),
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                &tr("common-settings-plugins-auto-title"),
                &tr("common-settings-plugins-auto-desc"),
                locked,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(12),
                        SwitchState::for_flag(
                            settings.plugins_auto_activate,
                            LockState::from_flag(locked),
                        ),
                        command_action(context, Command::SettingsTogglePluginsAutoActivate),
                    );
                },
            );
        },
    );
    section_card(
        writer,
        context,
        parent.child(20),
        &tr("common-settings-plugins-quota-card"),
        |writer| {
            info_row(writer, context, parent.child(21), &tr("common-settings-plugins-q-rpc"), "1 MiB");
            info_row(writer, context, parent.child(22), &tr("common-settings-plugins-q-conc"), "64 / 256 KiB");
            info_row(writer, context, parent.child(23), &tr("common-settings-plugins-q-slots"), "8 / 128 MiB");
            info_row(
                writer,
                context,
                parent.child(24),
                &tr("common-settings-plugins-q-hb"),
                &tr("common-settings-plugins-q-hb-val"),
            );
        },
    );
}

/// Emits the About page with product version, architecture, and license details.
pub(super) fn emit_about(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(writer, context, parent.child(10), &tr("common-settings-about-card"), |writer| {
        info_row(writer, context, parent.child(11), &tr("common-settings-about-ver"), env!("CARGO_PKG_VERSION"));
        info_row(writer, context, parent.child(12), &tr("common-settings-about-ui"), "KPUI (Apache-2.0)");
        info_row(writer, context, parent.child(13), &tr("common-settings-about-lic"), "GPL-3.0-or-later");
        info_row(
            writer,
            context,
            parent.child(14),
            &tr("common-settings-about-cfg"),
            &tr("common-settings-about-cfg-val"),
        );
    });
    section_card(
        writer,
        context,
        parent.child(20),
        &tr("common-settings-about-recent"),
        |writer| {
            let fallback = tr("common-settings-about-unmodified");
            let key_label = context
                .shell
                .settings
                .last_updated_key
                .as_deref()
                .unwrap_or(&fallback);
            info_row(writer, context, parent.child(21), &tr("common-settings-about-last-write"), key_label);
            if let Some(err) = &context.shell.settings.last_error {
                writer.text_styled(parent.child(22), context.styles.text.error, err);
            }
        },
    );
}
