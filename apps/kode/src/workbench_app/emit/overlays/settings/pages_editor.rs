// @author kongweiguang
#![deny(unsafe_code)]

//! Editor settings pages share the same in-memory draft.

use kpui::prelude::{NodeKey, SlotWriter};

use super::pages_idea::toggle;
use super::widgets::{self, form_row, section_card, segmented_selector};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

const EDITOR_GENERAL_ROWS: [(&str, &str, &str); 5] = [
    ("common-settings-wrap-title", "common-settings-wrap-desc", "editor.wordWrap"),
    ("common-settings-autosave-title", "common-settings-autosave-desc", "files.autoSave"),
    ("common-settings-linenum-title", "common-settings-linenum-desc", "editor.lineNumbers"),
    ("settings-whitespace-title", "settings-whitespace-desc", "editor.renderWhitespace"),
    ("settings-cursor-style-title", "settings-cursor-style-desc", "editor.cursorStyle"),
];

const EDITOR_FONT_ROWS: [(&str, &str, &str); 3] = [
    ("common-settings-fontsize-title", "common-settings-fontsize-desc", "editor.fontSize"),
    ("common-settings-tabsize-title", "common-settings-tabsize-desc", "editor.tabSize"),
    ("settings-font-family-title", "settings-font-family-desc", "editor.fontFamily"),
];

/// Groups everyday editor switches without changing the running editor before Apply.
pub(super) fn editor_general(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    let filter = widgets::should_filter_page_rows(context, &EDITOR_GENERAL_ROWS);
    let show = |idx: usize| {
        let (t, d, k) = EDITOR_GENERAL_ROWS[idx];
        widgets::row_visible(context, filter, t, d, k)
    };
    section_card(
        writer,
        context,
        node.child(10),
        &tr("settings-page-editor-general"),
        |writer| {
            if show(0) {
                toggle(
                    writer,
                    context,
                    node.child(11),
                    ("common-settings-wrap-title", "common-settings-wrap-desc"),
                    s.word_wrap,
                    command_action(context, Command::SettingsToggleWordWrap),
                );
            }
            if show(1) {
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
            }
            if show(2) {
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
            }
            if show(3) {
                whitespace_row(writer, context, node, &s.v5.render_whitespace);
            }
            if show(4) {
                cursor_style_row(writer, context, node, &s.v5.cursor_style);
            }
        },
    );
}

fn whitespace_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    render_whitespace: &str,
) {
    form_row(
        writer,
        context,
        node.child(14),
        &tr("settings-whitespace-title"),
        Some(&tr("settings-whitespace-desc")),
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
    form_row(
        writer,
        context,
        node.child(16),
        &tr("settings-cursor-style-title"),
        Some(&tr("settings-cursor-style-desc")),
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
    let filter = widgets::should_filter_page_rows(context, &EDITOR_FONT_ROWS);
    let show = |idx: usize| {
        let (t, d, k) = EDITOR_FONT_ROWS[idx];
        widgets::row_visible(context, filter, t, d, k)
    };
    section_card(
        writer,
        context,
        node.child(10),
        &tr("settings-page-font-tabs"),
        |writer| {
            if show(0) {
                form_row(
                    writer,
                    context,
                    node.child(11),
                    &tr("common-settings-fontsize-title"),
                    Some(&tr("common-settings-fontsize-desc")),
                    |writer| {
                        super::numeric_field::emit_font_size_field(writer, context, node.child(12));
                    },
                );
            }
            if show(1) {
                form_row(
                    writer,
                    context,
                    node.child(13),
                    &tr("common-settings-tabsize-title"),
                    Some(&tr("common-settings-tabsize-desc")),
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
            }
            if show(2) {
                super::font_family::emit_font_family_row(writer, context, node.child(15));
            }
        },
    );
}
