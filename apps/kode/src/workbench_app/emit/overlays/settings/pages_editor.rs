// @author kongweiguang
#![deny(unsafe_code)]

//! Editor settings pages share the same in-memory draft.

use kpui::prelude::{NodeKey, SlotWriter};

use super::pages_idea::toggle;
use super::widgets::{self, section_card, segmented_selector, setting_row};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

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
            whitespace_row(writer, context, node, &s.v5.render_whitespace);
            cursor_style_row(writer, context, node, &s.v5.cursor_style);
        },
    );
}

fn whitespace_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    render_whitespace: &str,
) {
    setting_row(
        writer,
        context,
        node.child(14),
        &tr("settings-whitespace-title"),
        &tr("settings-whitespace-desc"),
        |writer| {
            let none_lbl = tr("settings-whitespace-none");
            let sel_lbl = tr("settings-whitespace-selection");
            let all_lbl = tr("settings-whitespace-all");
            let options = [
                (
                    none_lbl.as_str(),
                    render_whitespace == "none",
                    widgets::h3_action(context, SettingsH3Action::SetRenderWhitespace(0)),
                ),
                (
                    sel_lbl.as_str(),
                    render_whitespace == "selection",
                    widgets::h3_action(context, SettingsH3Action::SetRenderWhitespace(1)),
                ),
                (
                    all_lbl.as_str(),
                    render_whitespace == "all",
                    widgets::h3_action(context, SettingsH3Action::SetRenderWhitespace(2)),
                ),
            ];
            segmented_selector(writer, context, node.child(15), &options);
        },
    );
}

fn cursor_style_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    cursor_style: &str,
) {
    setting_row(
        writer,
        context,
        node.child(16),
        &tr("settings-cursor-style-title"),
        &tr("settings-cursor-style-desc"),
        |writer| {
            let line_lbl = tr("settings-cursor-style-line");
            let block_lbl = tr("settings-cursor-style-block");
            let under_lbl = tr("settings-cursor-style-underline");
            let options = [
                (
                    line_lbl.as_str(),
                    cursor_style == "line",
                    widgets::h3_action(context, SettingsH3Action::SetCursorStyle(0)),
                ),
                (
                    block_lbl.as_str(),
                    cursor_style == "block",
                    widgets::h3_action(context, SettingsH3Action::SetCursorStyle(1)),
                ),
                (
                    under_lbl.as_str(),
                    cursor_style == "underline",
                    widgets::h3_action(context, SettingsH3Action::SetCursorStyle(2)),
                ),
            ];
            segmented_selector(writer, context, node.child(17), &options);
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
                    super::numeric_field::emit_font_size_field(writer, context, node.child(12));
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
            super::font_family::emit_font_family_row(writer, context, node.child(15));
        },
    );
}
