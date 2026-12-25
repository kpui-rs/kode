// @author kongweiguang
#![deny(unsafe_code)]

//! Settings pages for General, Files, Markdown, Format, Debug, Remote, AI, and Modules.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::widgets::{
    LockState, SwitchState, info_row, pill_switch, section_card, setting_row, trust_badge,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Emits the General category page (language, auto-save, session restore, config actions).
#[cold]
#[inline(never)]
pub(super) fn emit_general(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    section_card(writer, context, parent.child(10), &tr("common-settings-gen-card"), |writer| {
        info_row(writer, context, parent.child(11), &tr("common-settings-gen-lang"), &tr("common-settings-gen-lang-val"));
        setting_row(
            writer,
            context,
            parent.child(12),
            &tr("common-settings-autosave-title"),
            &tr("common-settings-autosave-desc"),
            false,
            |writer| {
                pill_switch(
                    writer,
                    context,
                    parent.child(13),
                    SwitchState::for_flag(settings.auto_save, LockState::Unlocked),
                    command_action(context, Command::SettingsToggleAutoSave),
                );
            },
        );
        info_row(
            writer,
            context,
            parent.child(14),
            &tr("common-settings-gen-layers"),
            "Default < Global < Profile < Workspace < Session",
        );
    });
}

/// Emits the Files & Search category page (reusing ignore-rule settings + outline follow).
#[cold]
#[inline(never)]
pub(super) fn emit_files(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    super::pages_services::emit_search(writer, context, parent);
    section_card(writer, context, parent.child(20), &tr("common-settings-files-card"), |writer| {
        info_row(writer, context, parent.child(21), &tr("common-settings-files-follow"), &tr("common-settings-enabled"));
    });
}

/// Emits the Markdown category page (split preview, sync scroll, TOC).
#[cold]
#[inline(never)]
pub(super) fn emit_markdown(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(writer, context, parent.child(10), &tr("common-settings-md-card"), |writer| {
        info_row(writer, context, parent.child(11), &tr("common-settings-md-mode"), &tr("common-settings-md-mode-val"));
        info_row(writer, context, parent.child(12), &tr("common-settings-md-sync"), &tr("common-settings-enabled"));
        info_row(writer, context, parent.child(13), &tr("common-settings-md-toc"), &tr("common-settings-md-toc-val"));
    });
}

/// Emits the Format category page (trust-gated external formatter commands).
#[cold]
#[inline(never)]
pub(super) fn emit_format(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let locked = context.shell.settings.is_locked("format.rust.command");
    section_card(writer, context, parent.child(10), &tr("common-settings-fmt-card"), |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            &tr("common-settings-fmt-cmd"),
            &tr("common-settings-fmt-desc"),
            locked,
            |writer| trust_badge(writer, context, parent.child(12), locked),
        );
        info_row(writer, context, parent.child(13), &tr("common-settings-fmt-on-save"), &tr("common-settings-fmt-on-save-val"));
    });
}

/// Emits the Debug category page (trust-gated debug adapters).
#[cold]
#[inline(never)]
pub(super) fn emit_debug(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let locked = context.shell.settings.is_locked("debug.rust.adapter");
    section_card(writer, context, parent.child(10), &tr("common-settings-dbg-card"), |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            &tr("common-settings-dbg-cmd"),
            &tr("common-settings-dbg-desc"),
            locked,
            |writer| trust_badge(writer, context, parent.child(12), locked),
        );
        info_row(writer, context, parent.child(13), &tr("common-settings-status-label"), &tr("common-settings-dbg-status-val"));
    });
}

/// Emits the Remote category page (SSH host config metadata).
#[cold]
#[inline(never)]
pub(super) fn emit_remote(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(writer, context, parent.child(10), &tr("common-settings-remote-card"), |writer| {
        info_row(writer, context, parent.child(11), &tr("common-settings-remote-conn"), &tr("common-settings-remote-conn-val"));
        info_row(writer, context, parent.child(12), &tr("common-settings-remote-threads"), &tr("common-settings-remote-threads-val"));
    });
}

/// Emits the AI category page (trust-gated endpoint policy).
#[cold]
#[inline(never)]
pub(super) fn emit_ai(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let locked = context.shell.settings.is_locked("ai.endpoint");
    section_card(writer, context, parent.child(10), &tr("common-settings-ai-card"), |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            &tr("common-settings-ai-endpoint"),
            &tr("common-settings-ai-desc"),
            locked,
            |writer| trust_badge(writer, context, parent.child(12), locked),
        );
        info_row(writer, context, parent.child(13), &tr("common-settings-ai-default"), &tr("common-settings-ai-default-val"));
    });
}

/// Emits the Modules page showing all 7 zero-thread subsystem gates and active worker count.
#[cold]
#[inline(never)]
pub(super) fn emit_modules(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let modules = context.shell.settings.v5.modules;
    let active_label = tr_args(
        "common-settings-mod-count",
        &[(
            "count",
            kode_core::i18n::ArgValue::Int(modules.enabled_worker_groups() as i64),
        )],
    );
    section_card(writer, context, parent.child(10), &tr("common-settings-mod-card"), |writer| {
        info_row(writer, context, parent.child(11), &tr("common-settings-mod-enabled"), &active_label);
        let rows = [
            ("Git", "common-settings-mod-git-desc", modules.git),
            ("Terminal", "common-settings-mod-term-desc", modules.terminal),
            ("LSP", "common-settings-mod-lsp-desc", modules.lsp),
            ("Plugins", "common-settings-mod-plugins-desc", modules.plugins),
            ("Debug", "common-settings-mod-debug-desc", modules.debug),
            ("Remote", "common-settings-mod-remote-desc", modules.remote),
            ("AI", "common-settings-mod-ai-desc", modules.ai),
        ];
        for (idx, (name, desc_key, enabled)) in rows.into_iter().enumerate() {
            let base = 20 + idx as u64 * 4;
            let desc = tr(desc_key);
            setting_row(
                writer,
                context,
                parent.child(base),
                name,
                &desc,
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(base + 1),
                        SwitchState::for_flag(enabled, LockState::Unlocked),
                        super::widgets::h3_action(
                            context,
                            crate::workbench_app::messages::settings_h3::SettingsH3Action::ToggleModule(
                                idx as u8,
                            ),
                        ),
                    );
                },
            );
        }
    });
}
