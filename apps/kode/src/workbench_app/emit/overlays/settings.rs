// @author kongweiguang
#![deny(unsafe_code)]

//! Winc-grade nine-category `900×600` Settings overlay with live sidebar search.

mod pages_general;
mod pages_services;
mod widgets;

use kpui::prelude::{IconId, NodeKey, SlotWriter};
use kpui::render::IconSource;

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, icon_button, key};
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::category_matches_query;

const CATEGORIES: [(&str, IconSource); 9] = [
    ("外观", KodeIcon::Palette.source()),
    ("编辑器", KodeIcon::Code.source()),
    ("终端", KodeIcon::Terminal.source()),
    ("快捷键", KodeIcon::Keyboard.source()),
    ("搜索", KodeIcon::Search.source()),
    ("Git", KodeIcon::GitBranch.source()),
    ("LSP", KodeIcon::Code.source()),
    ("插件", KodeIcon::Plugins.source()),
    ("关于", KodeIcon::Info.source()),
];

/// Emits the centered max-`900×600` Settings card with a `212px` searchable left sidebar.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.settings_open {
        return;
    }
    let scrim = key("kode/settings/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(command_action(context, Command::ToggleSettings));
    let card = key("kode/settings/card");
    writer.begin_container(card, context.styles.shell.controls.settings_card);
    writer.on_click(command_action(context, Command::Noop));
    emit_header(writer, context, card);
    writer.container(
        card.child(2),
        context.styles.shell.controls.settings_body,
        |writer| {
            emit_sidebar(writer, context, card.child(2));
            emit_content(writer, context, card.child(2));
        },
    );
    writer.end();
    writer.end();
}

/// Emits the compact Settings header with title, active trust pill, and close button.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let node = parent.child(1);
    writer.container(node, context.styles.shell.settings.header, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.header_group,
            |writer| {
                writer.icon(node.child(2), IconId::Settings, context.styles.text.muted);
                writer.text_static(
                    node.child(3),
                    context.styles.shell.settings.header_title,
                    "设置",
                );
                widgets::trust_badge(
                    writer,
                    context,
                    node.child(4),
                    !context.shell.settings.workspace_trusted,
                );
            },
        );
        icon_button(
            writer,
            node.child(5),
            context.styles.shell.controls.icon_button,
            IconId::Close,
            context.styles.text.muted,
            command_action(context, Command::ToggleSettings),
        );
    });
}

/// Emits the `212px` searchable left sidebar containing all matching categories.
fn emit_sidebar(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let node = parent.child(1);
    let query = &context.shell.settings.search_query;
    writer.container(node, context.styles.shell.settings.sidebar, |writer| {
        emit_search_box(writer, context, node.child(100));
        let mut matched = 0_usize;
        for (index, (label, icon)) in CATEGORIES.into_iter().enumerate() {
            if !category_matches_query(index, label, query) {
                continue;
            }
            matched += 1;
            let active = context.shell.settings_category == index;
            let style = if active {
                context.styles.shell.settings.nav_item_active
            } else {
                context.styles.shell.settings.nav_item
            };
            let foreground = if active {
                context.styles.text.white
            } else {
                context.styles.text.muted
            };
            let row = node.child(index as u64);
            writer.begin_container(row, style);
            writer.on_click(command_action(context, Command::SettingsCategory(index)));
            writer.icon_source(row.child(1), icon, foreground);
            writer.text_static(row.child(2), foreground, label);
            writer.end();
        }
        if matched == 0 {
            writer.text_static(node.child(101), context.styles.text.dim, "未找到匹配分类");
        }
    });
}

/// Emits the rounded live sidebar search bar with click-to-focus and quick clear.
fn emit_search_box(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let settings = &context.shell.settings;
    let box_style = if settings.search_focused {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    writer.begin_container(node, box_style);
    writer.on_click(command_action(context, Command::SettingsFocusSearch));
    writer.icon(node.child(1), IconId::Search, context.styles.text.dim);
    let (label, style) = if settings.search_query.is_empty() {
        ("搜索设置…", context.styles.text.dim)
    } else {
        (settings.search_query.as_str(), context.styles.text.body)
    };
    writer.text_styled(node.child(2), style, label);
    if !settings.search_query.is_empty() {
        icon_button(
            writer,
            node.child(3),
            context.styles.shell.controls.header_icon_button,
            IconId::Close,
            context.styles.text.dim,
            command_action(context, Command::SettingsClearSearch),
        );
    }
    writer.end();
}

/// Emits the selected category page with crisp rounded cards and zero blank heading gap.
fn emit_content(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let node = parent.child(2);
    let category = context.shell.settings_category.min(CATEGORIES.len() - 1);
    let (label, _) = CATEGORIES[category];
    writer.container(node, context.styles.shell.settings.main_col, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, label);
        match category {
            0 => pages_general::emit_appearance(writer, context, node),
            1 => pages_general::emit_editor(writer, context, node),
            2 => pages_general::emit_terminal(writer, context, node),
            3 => pages_general::emit_shortcuts(writer, context, node),
            4 => pages_services::emit_search(writer, context, node),
            5 => pages_services::emit_git(writer, context, node),
            6 => pages_services::emit_lsp(writer, context, node),
            7 => pages_services::emit_plugins(writer, context, node),
            _ => pages_services::emit_about(writer, context, node),
        }
    });
}
