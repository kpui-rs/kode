// @author kongweiguang
#![deny(unsafe_code)]

//! Settings pages for Appearance, Editor, Terminal, and Keyboard Shortcuts.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::provenance::{SettingRowMeta, setting_row_with_meta};
use super::widgets::{SwitchState, numeric_stepper, pill_switch, section_card, segmented_selector};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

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
            setting_row_with_meta(
                writer,
                context,
                parent.child(13),
                SettingRowMeta {
                    title: &tr("common-settings-follow-sys-title"),
                    description: &tr("common-settings-follow-sys-desc"),
                    jsonc_key: "workbench.followSystemTheme",
                },
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(14),
                        SwitchState::for_flag(context.shell.settings.v5.follow_system_theme),
                        super::widgets::h3_action(
                            context,
                            SettingsH3Action::ToggleFollowSystemTheme,
                        ),
                    );
                },
            );
            setting_row_with_meta(
                writer,
                context,
                parent.child(15),
                SettingRowMeta {
                    title: &tr("common-settings-minimap-title"),
                    description: &tr("common-settings-minimap-desc"),
                    jsonc_key: "editor.minimap",
                },
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(16),
                        SwitchState::for_flag(context.shell.settings.minimap),
                        command_action(context, Command::SettingsToggleMinimap),
                    );
                },
            );
            let density_lbl = tr("common-settings-density-label");
            writer.text_styled(parent.child(17), context.styles.text.body, &density_lbl);
            super::widgets::density_selector(writer, context, parent.child(18));
            emit_icon_theme_row(writer, context, parent);
            emit_render_backend_row(writer, context, parent);
            super::backdrop_row::emit_window_backdrop_row(writer, context, parent);
        },
    );
}

/// Emits the pluggable file/folder vector icon theme selector (`Seti | Minimal | Lucide`).
fn emit_icon_theme_row(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    use crate::workbench_app::messages::settings_h3::SettingsH3Action;
    setting_row_with_meta(
        writer,
        context,
        parent.child(21),
        SettingRowMeta {
            title: &tr("common-settings-icon-theme-title"),
            description: &tr("common-settings-icon-theme-desc"),
            jsonc_key: "workbench.iconTheme",
        },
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
    setting_row_with_meta(
        writer,
        context,
        parent.child(19),
        SettingRowMeta {
            title: &tr("common-settings-backend-title"),
            description: &tr("common-settings-backend-desc"),
            jsonc_key: "render.backend",
        },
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
            super::editor_extra_rows::emit_editor_visual_rows(writer, context, parent);
        },
    );
    section_card(
        writer,
        context,
        parent.child(20),
        &tr("common-settings-editor-save-card"),
        |writer| {
            setting_row_with_meta(
                writer,
                context,
                parent.child(21),
                SettingRowMeta {
                    title: &tr("common-settings-autosave-title"),
                    description: &tr("common-settings-autosave-desc"),
                    jsonc_key: "files.autoSave",
                },
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(22),
                        SwitchState::for_flag(context.shell.settings.auto_save),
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
    setting_row_with_meta(
        writer,
        context,
        parent.child(11),
        SettingRowMeta {
            title: &tr("common-settings-fontsize-title"),
            description: &tr("common-settings-fontsize-desc"),
            jsonc_key: "editor.fontSize",
        },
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
    setting_row_with_meta(
        writer,
        context,
        parent.child(19),
        SettingRowMeta {
            title: &tr("common-settings-ligatures-title"),
            description: &tr("common-settings-ligatures-desc"),
            jsonc_key: "editor.fontLigatures",
        },
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(23),
                SwitchState::for_flag(settings.v5.font_config.ligatures),
                super::widgets::h3_action(
                    context,
                    crate::workbench_app::messages::settings_h3::SettingsH3Action::ToggleFontLigatures,
                ),
            );
        },
    );
    super::widgets::font_family_bar(writer, context, parent.child(24));
    setting_row_with_meta(
        writer,
        context,
        parent.child(13),
        SettingRowMeta {
            title: &tr("common-settings-tabsize-title"),
            description: &tr("common-settings-tabsize-desc"),
            jsonc_key: "editor.tabSize",
        },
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
    setting_row_with_meta(
        writer,
        context,
        parent.child(15),
        SettingRowMeta {
            title: &tr("common-settings-wrap-title"),
            description: &tr("common-settings-wrap-desc"),
            jsonc_key: "editor.wordWrap",
        },
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(16),
                SwitchState::for_flag(settings.word_wrap),
                command_action(context, Command::SettingsToggleWordWrap),
            );
        },
    );
    setting_row_with_meta(
        writer,
        context,
        parent.child(17),
        SettingRowMeta {
            title: &tr("common-settings-linenum-title"),
            description: &tr("common-settings-linenum-desc"),
            jsonc_key: "editor.lineNumbers",
        },
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(18),
                SwitchState::for_flag(settings.line_numbers),
                command_action(context, Command::SettingsToggleLineNumbers),
            );
        },
    );
}
