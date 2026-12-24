// @author kongweiguang

//! Clamped nine-category Settings preview with a working Dark/Light appearance switch.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, command_action, icon_button, key, text_button};
use crate::workbench_app::messages::Command;
use crate::workbench_app::theme::UiTheme;

const CATEGORIES: [(&str, IconId); 9] = [
    ("外观", IconId::Palette),
    ("编辑器", IconId::Code),
    ("终端", IconId::Terminal),
    ("快捷键", IconId::Keyboard),
    ("搜索", IconId::Search),
    ("Git", IconId::GitBranch),
    ("LSP", IconId::Code),
    ("插件", IconId::Plugins),
    ("关于", IconId::Info),
];

/// Emits the centered max-900x600 Settings card, clamped by its grow/max styles.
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
            emit_categories(writer, context, card.child(2));
            emit_content(writer, context, card.child(2));
        },
    );
    writer.end();
    writer.end();
}

/// Emits the Settings title and explicit close icon.
fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: kpui::prelude::NodeKey,
) {
    let node = parent.child(1);
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_static(node.child(1), context.styles.text.title, "设置");
        icon_button(
            writer,
            node.child(2),
            context.styles.shell.controls.icon_button,
            IconId::Close,
            context.styles.text.muted,
            command_action(context, Command::ToggleSettings),
        );
    });
}

/// Emits all nine categories in the required order.
fn emit_categories(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: kpui::prelude::NodeKey,
) {
    let node = parent.child(1);
    writer.container(node, context.styles.shell.controls.settings_nav, |writer| {
        for (index, (label, icon)) in CATEGORIES.into_iter().enumerate() {
            let active = context.shell.settings_category == index;
            let style = if active {
                context.styles.shell.controls.button_primary
            } else {
                context.styles.shell.controls.button
            };
            let foreground = if active {
                context.styles.text.white
            } else {
                context.styles.text.muted
            };
            let row = node.child(index as u64);
            writer.begin_container(row, style);
            writer.on_click(command_action(context, Command::SettingsCategory(index)));
            writer.icon(row.child(1), icon, foreground);
            writer.text_static(row.child(2), foreground, label);
            writer.end();
        }
    });
}

/// Emits the selected category, with a live theme switch inside Appearance.
fn emit_content(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: kpui::prelude::NodeKey,
) {
    let node = parent.child(2);
    writer.container(
        node,
        context.styles.shell.controls.settings_main,
        |writer| {
            let (label, _) = CATEGORIES[context.shell.settings_category.min(8)];
            writer.text_styled(node.child(1), context.styles.text.title, label);
            if context.shell.settings_category == 0 {
                writer.text_static(node.child(2), context.styles.text.body, "主题");
                writer.container(
                    node.child(3),
                    context.styles.shell.frame.topbar_group,
                    |writer| {
                        theme_button(writer, context, node.child(4), UiTheme::Dark, "Dark");
                        theme_button(writer, context, node.child(5), UiTheme::Light, "Light");
                    },
                );
            } else {
                writer.text_static(
                    node.child(2),
                    context.styles.text.muted,
                    "完整 JSONC 设置将在 WP-P1 提供。",
                );
            }
        },
    );
}

/// Emits one real runtime theme action with active appearance feedback.
fn theme_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    theme: UiTheme,
    label: &'static str,
) {
    let active = context.shell.theme == theme;
    let style = if active {
        context.styles.shell.controls.button_primary
    } else {
        context.styles.shell.controls.button
    };
    let foreground = if active {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    text_button(
        writer,
        node,
        style,
        label,
        foreground,
        context.routes.set_theme.bind(theme.raw()),
    );
}
