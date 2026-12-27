// @author kongweiguang
#![deny(unsafe_code)]

//! Editor settings pages share the same in-memory draft.

use super::pages_idea::toggle;
use super::widgets::{numeric_stepper, section_card, segmented_selector, setting_row};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use kpui::prelude::{NodeKey, SlotWriter};

/// Groups everyday editor switches without changing the running editor before Apply.
pub(super) fn editor_general(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    section_card(
        writer,
        context,
        node.child(10),
        &tr("settings-page-editor-general"),
        |writer| {
            toggle(
                writer,
                context,
                node.child(11),
                ("common-settings-wrap-title", "common-settings-wrap-desc"),
                s.word_wrap,
                command_action(context, Command::SettingsToggleWordWrap),
            );
            toggle(
                writer,
                context,
                node.child(12),
                (
                    "common-settings-autosave-title",
                    "common-settings-autosave-desc",
                ),
                s.auto_save,
                command_action(context, Command::SettingsToggleAutoSave),
            );
            toggle(
                writer,
                context,
                node.child(13),
                (
                    "common-settings-linenum-title",
                    "common-settings-linenum-desc",
                ),
                s.line_numbers,
                command_action(context, Command::SettingsToggleLineNumbers),
            );
            toggle(
                writer,
                context,
                node.child(14),
                (
                    "common-settings-minimap-title",
                    "common-settings-minimap-desc",
                ),
                s.minimap,
                command_action(context, Command::SettingsToggleMinimap),
            );
        },
    );
}

/// Places the numeric font control and tab size selector on consistently aligned rows.
pub(super) fn editor_font(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    section_card(
        writer,
        context,
        node.child(10),
        &tr("settings-page-font-tabs"),
        |writer| {
            setting_row(
                writer,
                context,
                node.child(11),
                &tr("common-settings-fontsize-title"),
                &tr("common-settings-fontsize-desc"),
                |writer| {
                    numeric_stepper(
                        writer,
                        context,
                        node.child(12),
                        &format!("{} px", s.font_size),
                        Command::SettingsFontSizeDec,
                        Command::SettingsFontSizeInc,
                    );
                },
            );
            setting_row(
                writer,
                context,
                node.child(13),
                &tr("common-settings-tabsize-title"),
                &tr("common-settings-tabsize-desc"),
                |writer| {
                    let options = [
                        (
                            "2",
                            s.tab_size == 2,
                            command_action(context, Command::SettingsTabSize2),
                        ),
                        (
                            "4",
                            s.tab_size == 4,
                            command_action(context, Command::SettingsTabSize4),
                        ),
                        (
                            "8",
                            s.tab_size == 8,
                            command_action(context, Command::SettingsTabSize8),
                        ),
                    ];
                    segmented_selector(writer, context, node.child(14), &options);
                },
            );
        },
    );
}
