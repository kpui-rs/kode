// @author kongweiguang
#![deny(unsafe_code)]

//! 16-category `800×560` Settings Center overlay with `200px` grouped sidebar search.

mod pages_extra;
mod pages_general;
mod pages_services;
#[cfg(test)]
mod tests_wp_g3;
#[cfg(test)]
mod tests_wp_h3;
mod widgets;

use kode_core::workbench::SettingsCategory16;
use kpui::prelude::{IconId, NodeKey, SemanticRole, SlotWriter};
use kpui::render::IconSource;

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, icon_button_a11y, key, text_button};
use crate::workbench_app::messages::Command;

/// Canonical Settings Center card width (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_WIDTH_PX: f32 = 800.0;
/// Canonical Settings Center card height (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_HEIGHT_PX: f32 = 560.0;
/// Canonical Settings Center left sidebar width (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_NAV_WIDTH_PX: f32 = 200.0;
/// Canonical Settings Center header height (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_HEADER_HEIGHT_PX: f32 = 52.0;
/// Canonical Settings Center outer card radius (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_RADIUS_CARD_PX: f32 = 12.0;
/// Canonical single-line setting row height (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_ROW_HEIGHT_PX: f32 = 40.0;
/// Canonical setting row height when description text is shown (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_ROW_DESC_HEIGHT_PX: f32 = 54.0;
/// Canonical pill switch track width (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_SWITCH_W_PX: f32 = 32.0;
/// Canonical pill switch track height (logical px).
#[cfg(test)]
pub(crate) const SETTINGS_SWITCH_H_PX: f32 = 18.0;

/// Sidebar groups organizing all 16 categories in blueprint order.
const SIDEBAR_GROUPS: [(&str, [SettingsCategory16; 4], usize); 5] = [
    (
        "基础",
        [
            SettingsCategory16::General,
            SettingsCategory16::Appearance,
            SettingsCategory16::Editor,
            SettingsCategory16::Files,
        ],
        4,
    ),
    (
        "语言与格式",
        [
            SettingsCategory16::Markdown,
            SettingsCategory16::Format,
            SettingsCategory16::LanguageServices,
            SettingsCategory16::Git,
        ],
        4,
    ),
    (
        "工具",
        [
            SettingsCategory16::Terminal,
            SettingsCategory16::Debug,
            SettingsCategory16::Remote,
            SettingsCategory16::Remote,
        ],
        3,
    ),
    (
        "扩展与功能",
        [
            SettingsCategory16::Plugins,
            SettingsCategory16::Ai,
            SettingsCategory16::Modules,
            SettingsCategory16::Modules,
        ],
        3,
    ),
    (
        "系统",
        [
            SettingsCategory16::Keys,
            SettingsCategory16::About,
            SettingsCategory16::About,
            SettingsCategory16::About,
        ],
        2,
    ),
];

/// Returns the vector icon associated with one of the 16 Settings categories.
const fn category_icon(category: SettingsCategory16) -> IconSource {
    match category {
        SettingsCategory16::General => KodeIcon::Settings.source(),
        SettingsCategory16::Appearance => KodeIcon::Palette.source(),
        SettingsCategory16::Editor => KodeIcon::Code.source(),
        SettingsCategory16::Files => KodeIcon::Folder.source(),
        SettingsCategory16::Markdown => KodeIcon::Preview.source(),
        SettingsCategory16::Format => KodeIcon::Sliders.source(),
        SettingsCategory16::LanguageServices => KodeIcon::Code.source(),
        SettingsCategory16::Git => KodeIcon::GitBranch.source(),
        SettingsCategory16::Terminal => KodeIcon::Terminal.source(),
        SettingsCategory16::Debug => KodeIcon::Breakpoint.source(),
        SettingsCategory16::Remote => KodeIcon::Refresh.source(),
        SettingsCategory16::Plugins => KodeIcon::Plugins.source(),
        SettingsCategory16::Ai => KodeIcon::Info.source(),
        SettingsCategory16::Modules => KodeIcon::Sliders.source(),
        SettingsCategory16::Keys => KodeIcon::Keyboard.source(),
        SettingsCategory16::About => KodeIcon::Info.source(),
    }
}

/// Maps legacy `settings_category` indices `0..9` backwards-compatibly while exposing all 16.
const CATEGORY_ROUTE_ORDER: [SettingsCategory16; 16] = [
    SettingsCategory16::Appearance,
    SettingsCategory16::Editor,
    SettingsCategory16::Terminal,
    SettingsCategory16::Keys,
    SettingsCategory16::Files,
    SettingsCategory16::Git,
    SettingsCategory16::LanguageServices,
    SettingsCategory16::Plugins,
    SettingsCategory16::About,
    SettingsCategory16::General,
    SettingsCategory16::Markdown,
    SettingsCategory16::Format,
    SettingsCategory16::Debug,
    SettingsCategory16::Remote,
    SettingsCategory16::Ai,
    SettingsCategory16::Modules,
];

/// Localized sidebar display title preserving existing Chinese category labels.
const fn category_label_zh(category: SettingsCategory16) -> &'static str {
    match category {
        SettingsCategory16::General => "通用",
        SettingsCategory16::Appearance => "外观",
        SettingsCategory16::Editor => "编辑器",
        SettingsCategory16::Files => "搜索",
        SettingsCategory16::Markdown => "Markdown",
        SettingsCategory16::Format => "格式化",
        SettingsCategory16::LanguageServices => "LSP",
        SettingsCategory16::Git => "Git",
        SettingsCategory16::Terminal => "终端",
        SettingsCategory16::Debug => "调试",
        SettingsCategory16::Remote => "远程",
        SettingsCategory16::Plugins => "插件",
        SettingsCategory16::Ai => "AI",
        SettingsCategory16::Modules => "模块",
        SettingsCategory16::Keys => "快捷键",
        SettingsCategory16::About => "关于",
    }
}

/// Returns whether a 16-category sidebar entry matches `query` (English or Chinese).
pub(crate) fn category16_matches_query(category: SettingsCategory16, query: &str) -> bool {
    let trimmed = query.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return true;
    }
    category.label().to_ascii_lowercase().contains(&trimmed)
        || category_label_zh(category)
            .to_ascii_lowercase()
            .contains(&trimmed)
        || category.keywords().to_ascii_lowercase().contains(&trimmed)
}

/// Emits the centered `800×560` Settings Center card with a `200px` grouped searchable sidebar.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.settings_open {
        return;
    }
    let scrim = key("kode/settings/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(command_action(context, Command::ToggleSettings));
    let card = key("kode/settings/card");
    writer.begin_container(card, context.styles.shell.controls.settings_card);
    writer.on_click(widgets::h3_action(
        context,
        crate::workbench_app::messages::settings_h3::SettingsH3Action::AbsorbCardClick,
    ));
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

/// Emits the `52px` Settings header with title, trust pill, Open JSON/Tab/Export actions, and Close.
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
                if !context.shell.settings.workspace_trusted {
                    let badge_node = node.child(4);
                    writer.begin_container(badge_node, context.styles.shell.frame.fit_row);
                    writer.on_click(command_action(
                        context,
                        Command::SettingsToggleWorkspaceTrust,
                    ));
                    writer.a11y(SemanticRole::ToggleButton, "信任工作区");
                    widgets::trust_badge(writer, context, badge_node.child(1), true);
                    writer.end();
                }
            },
        );
        writer.container(
            node.child(6),
            context.styles.shell.settings.header_group,
            |writer| {
                use crate::workbench_app::messages::settings_h3::SettingsH3Action;
                for (idx, (label, action)) in [
                    ("打开 JSON", SettingsH3Action::OpenJson),
                    ("标签打开", SettingsH3Action::OpenInTab),
                    ("导出", SettingsH3Action::ExportSettings),
                    ("导入", SettingsH3Action::ImportSettings),
                ]
                .into_iter()
                .enumerate()
                {
                    text_button(
                        writer,
                        node.child(10 + idx as u64),
                        context.styles.shell.settings.header_btn,
                        label,
                        context.styles.text.muted,
                        widgets::h3_action(context, action),
                    );
                }
                icon_button_a11y(
                    writer,
                    node.child(5),
                    context.styles.shell.controls.icon_button,
                    IconId::Close,
                    context.styles.text.muted,
                    command_action(context, Command::ToggleSettings),
                    (SemanticRole::Button, "关闭设置"),
                );
            },
        );
    });
}

/// Emits the `200px` grouped searchable left sidebar containing all 16 matching categories.
fn emit_sidebar(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let node = parent.child(1);
    let query = &context.shell.settings.search_query;
    let active_cat = active_category(context);
    writer.container(node, context.styles.shell.settings.sidebar, |writer| {
        emit_search_box(writer, context, node.child(100));
        let mut matched = 0_usize;
        for (group_idx, (group_title, entries, count)) in SIDEBAR_GROUPS.into_iter().enumerate() {
            let group_matches: Vec<SettingsCategory16> = entries[..count]
                .iter()
                .copied()
                .filter(|cat| category16_matches_query(*cat, query))
                .collect();
            if group_matches.is_empty() {
                continue;
            }
            writer.text_static(
                node.child(200 + group_idx as u64),
                context.styles.shell.settings.group_label,
                group_title,
            );
            for cat in group_matches {
                matched += 1;
                let index = CATEGORY_ROUTE_ORDER
                    .iter()
                    .position(|c| *c == cat)
                    .unwrap_or(0);
                let active = cat == active_cat;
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
                writer.a11y(SemanticRole::ListItem, category_label_zh(cat));
                writer.icon_source(row.child(1), category_icon(cat), foreground);
                writer.text_static(row.child(2), foreground, category_label_zh(cat));
                writer.end();
            }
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
    writer.a11y(SemanticRole::TextBox, "搜索设置");
    writer.icon(node.child(1), IconId::Search, context.styles.text.dim);
    let (label, style) = if settings.search_query.is_empty() {
        ("搜索设置…", context.styles.text.dim)
    } else {
        (settings.search_query.as_str(), context.styles.text.body)
    };
    writer.text_styled(node.child(2), style, label);
    if !settings.search_query.is_empty() {
        icon_button_a11y(
            writer,
            node.child(3),
            context.styles.shell.controls.header_icon_button,
            IconId::Close,
            context.styles.text.dim,
            command_action(context, Command::SettingsClearSearch),
            (SemanticRole::Button, "清空搜索"),
        );
    }
    writer.end();
}

/// Resolves the active `SettingsCategory16` from `shell.settings_category`.
fn active_category(context: &RenderContext<'_>) -> SettingsCategory16 {
    CATEGORY_ROUTE_ORDER
        .get(context.shell.settings_category)
        .copied()
        .unwrap_or(context.shell.settings.v5.active_category)
}

/// Emits the selected category page across all 16 Settings categories plus modified status bar.
fn emit_content(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let node = parent.child(2);
    let category = active_category(context);
    writer.container(node, context.styles.shell.settings.main_col, |writer| {
        writer.text_styled(
            node.child(1),
            context.styles.text.title,
            category_label_zh(category),
        );
        widgets::modified_bar(writer, context, node.child(2));
        match category {
            SettingsCategory16::General => pages_extra::emit_general(writer, context, node),
            SettingsCategory16::Appearance => pages_general::emit_appearance(writer, context, node),
            SettingsCategory16::Editor => pages_general::emit_editor(writer, context, node),
            SettingsCategory16::Files => pages_extra::emit_files(writer, context, node),
            SettingsCategory16::Markdown => pages_extra::emit_markdown(writer, context, node),
            SettingsCategory16::Format => pages_extra::emit_format(writer, context, node),
            SettingsCategory16::LanguageServices => pages_services::emit_lsp(writer, context, node),
            SettingsCategory16::Git => pages_services::emit_git(writer, context, node),
            SettingsCategory16::Terminal => pages_general::emit_terminal(writer, context, node),
            SettingsCategory16::Debug => pages_extra::emit_debug(writer, context, node),
            SettingsCategory16::Remote => pages_extra::emit_remote(writer, context, node),
            SettingsCategory16::Plugins => pages_services::emit_plugins(writer, context, node),
            SettingsCategory16::Ai => pages_extra::emit_ai(writer, context, node),
            SettingsCategory16::Modules => pages_extra::emit_modules(writer, context, node),
            SettingsCategory16::Keys => pages_general::emit_shortcuts(writer, context, node),
            SettingsCategory16::About => pages_services::emit_about(writer, context, node),
        }
    });
}
