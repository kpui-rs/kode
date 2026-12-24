// @author kongweiguang

//! Actionable stripe overflow, topbar (`☰`/project/branch), and Explorer `⋮` popups.

use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::common::{RenderContext, command_action, key, panel_action, text_button};
use super::super::stripes::zone_raw;
use crate::workbench_app::messages::{Command, WindowAction, pack_panel_area};
use crate::workbench_app::shell_state::{DockArea, PanelId, PopupKind};
use crate::workbench_app::theme::UiTheme;

/// Emits either the active stripe overflow menu or the active topbar/Explorer popup.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if let Some(zone) = context.shell.overflow_zone {
        emit_stripe_overflow(writer, context, zone);
        return;
    }
    if let Some(popup) = context.shell.open_popup {
        emit_popup(writer, context, popup);
    }
}

/// Emits the current zone's complete panel list, including hidden and overflowed tools.
fn emit_stripe_overflow(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    zone: crate::workbench_app::shell_state::StripeZone,
) {
    let scrim = key("kode/overflow/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(context.routes.toggle_overflow.bind(zone_raw(zone)));
    let menu = key("kode/overflow/menu");
    writer.begin_container(menu, context.styles.shell.controls.menu);
    writer.on_click(command_action(context, Command::Noop));
    for panel in PanelId::ALL
        .into_iter()
        .filter(|panel| context.shell.placement(*panel).zone == zone)
    {
        emit_panel_row(writer, context, menu, panel);
    }
    writer.end();
    writer.end();
}

/// Emits one tool row and its explicit presentation-only actions.
fn emit_panel_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    panel: PanelId,
) {
    let node = parent.child(panel.raw());
    let hidden = context.shell.placement(panel).hidden;
    writer.begin_container(node, context.styles.shell.dock.tree_row);
    writer.on_click(panel_action(context, panel));
    writer.icon(node.child(1), panel.icon(), context.styles.text.muted);
    writer.text_styled(node.child(2), context.styles.text.body, panel.label());
    writer.container(
        node.child(3),
        context.styles.shell.frame.topbar_group,
        |writer| {
            for area in DockArea::ALL {
                let label = match area {
                    DockArea::Left => "左",
                    DockArea::Right => "右",
                    DockArea::Bottom => "底",
                };
                text_button(
                    writer,
                    node.child(10 + area.raw()),
                    context.styles.shell.controls.button,
                    label,
                    context.styles.text.muted,
                    context.routes.move_panel.bind(pack_panel_area(panel, area)),
                );
            }
            let (label, action) = if hidden {
                ("恢复", context.routes.restore_panel.bind(panel.raw()))
            } else {
                ("隐藏", context.routes.hide_panel.bind(panel.raw()))
            };
            text_button(
                writer,
                node.child(20),
                context.styles.shell.controls.button,
                label,
                context.styles.text.muted,
                action,
            );
        },
    );
    writer.end();
}

/// Emits one actionable popup card with click-outside dismissal.
fn emit_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, popup: PopupKind) {
    let scrim = key("kode/popup/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(command_action(context, Command::CloseOverlays));
    let menu = key("kode/popup/menu");
    writer.begin_container(menu, context.styles.shell.controls.menu);
    writer.on_click(command_action(context, Command::Noop));
    match popup {
        PopupKind::Menu => emit_hamburger_menu(writer, context, menu),
        PopupKind::Project => emit_project_popup(writer, context, menu),
        PopupKind::Branch => emit_branch_popup(writer, context, menu),
        PopupKind::ExplorerMore => emit_explorer_popup(writer, context, menu),
        PopupKind::TabOverflow => emit_tab_overflow_popup(writer, context, menu),
    }
    writer.end();
    writer.end();
}

/// Emits the topbar `☰` menu with real file, theme, panel, and negotiated exit actions.
fn emit_hamburger_menu(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let (next_theme, theme_label) = match context.shell.theme {
        UiTheme::Dark => (UiTheme::Light, "切换为浅色主题"),
        UiTheme::Light => (UiTheme::Dark, "切换为深色主题"),
    };
    popup_item(
        writer,
        context,
        menu.child(1),
        IconId::NewFile,
        "新建文件",
        command_action(context, Command::NewFile),
    );
    popup_item(
        writer,
        context,
        menu.child(2),
        IconId::File,
        "保存",
        command_action(context, Command::SaveActive),
    );
    popup_item(
        writer,
        context,
        menu.child(3),
        IconId::Settings,
        "设置",
        command_action(context, Command::ToggleSettings),
    );
    popup_item(
        writer,
        context,
        menu.child(4),
        IconId::Palette,
        theme_label,
        context.routes.set_theme.bind(next_theme.raw()),
    );
    popup_item(
        writer,
        context,
        menu.child(5),
        IconId::Folder,
        "切换左侧面板",
        command_action(context, Command::ToggleLeftDock),
    );
    popup_item(
        writer,
        context,
        menu.child(6),
        IconId::Terminal,
        "切换底部面板",
        command_action(context, Command::ToggleBottomDock),
    );
    popup_item(
        writer,
        context,
        menu.child(7),
        IconId::Close,
        "退出 Kode",
        context.routes.window_action.bind(WindowAction::Close.raw()),
    );
}

/// Emits the topbar project pill popup showing the active workspace name and actions.
fn emit_project_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    popup_header(writer, context, menu.child(1), &context.view.title);
    popup_item(
        writer,
        context,
        menu.child(2),
        IconId::Refresh,
        "刷新工作区",
        command_action(context, Command::RefreshExplorer),
    );
    popup_item(
        writer,
        context,
        menu.child(3),
        IconId::Settings,
        "打开设置",
        command_action(context, Command::ToggleSettings),
    );
}

/// Emits the topbar branch pill popup with real Git refresh, log, and Commit actions.
fn emit_branch_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    popup_header(writer, context, menu.child(1), &context.view.branch);
    popup_item(
        writer,
        context,
        menu.child(2),
        IconId::Refresh,
        "刷新 Git 状态",
        command_action(context, Command::RefreshExplorer),
    );
    popup_item(
        writer,
        context,
        menu.child(3),
        IconId::GitBranch,
        "打开 Git 日志",
        command_action(context, Command::OpenGitLog),
    );
    popup_item(
        writer,
        context,
        menu.child(4),
        IconId::Code,
        "打开提交面板",
        command_action(context, Command::OpenCommit),
    );
}

/// Emits the Explorer header `⋮` popup with ignored-file toggle, collapse, and refresh.
fn emit_explorer_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let ignored_label = if context.shell.show_ignored_files {
        "隐藏忽略文件"
    } else {
        "显示忽略文件"
    };
    popup_item(
        writer,
        context,
        menu.child(1),
        IconId::File,
        ignored_label,
        command_action(context, Command::ToggleIgnoredFiles),
    );
    popup_item(
        writer,
        context,
        menu.child(2),
        IconId::CollapseAll,
        "折叠全部",
        command_action(context, Command::CollapseAllDirs),
    );
    popup_item(
        writer,
        context,
        menu.child(3),
        IconId::Refresh,
        "刷新",
        command_action(context, Command::RefreshExplorer),
    );
}

/// Computes how many tab-overflow rows fit vertically inside the live viewport.
pub(crate) fn tab_overflow_max_rows(viewport_height: f32) -> usize {
    let raw = ((viewport_height - 24.0 - 12.0 - 32.0 - 32.0) / 30.0).floor();
    if !raw.is_finite() || raw < 1.0 {
        1
    } else {
        raw as usize
    }
}

/// Emits one viewport-bounded page of hidden tabs with `Prev` / `Next` controls when needed.
fn emit_tab_overflow_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    popup_header(writer, context, menu.child(1), "隐藏的标签页");
    let hidden = super::super::editor::hidden_tabs(context);
    let max_rows = tab_overflow_max_rows(context.viewport.height.0);
    let total_pages = hidden.len().div_ceil(max_rows).max(1);
    let page = context
        .shell
        .tab_overflow_page
        .min(total_pages.saturating_sub(1));
    let start = page.saturating_mul(max_rows);
    for (slot, tab) in hidden.iter().skip(start).take(max_rows).enumerate() {
        let label = if tab.dirty {
            format!("• {}", tab.label)
        } else {
            tab.label.clone()
        };
        popup_item(
            writer,
            context,
            menu.child(10 + slot as u64),
            IconId::File,
            &label,
            context.routes.activate_tab.bind(tab.view_id.raw()),
        );
    }
    if hidden.len() > max_rows {
        let pager = menu.child(2);
        writer.container(pager, context.styles.shell.dock.header, |writer| {
            let prev_cmd = if page > 0 {
                Command::TabOverflowPrev
            } else {
                Command::Noop
            };
            let prev_style = if page > 0 {
                context.styles.text.body
            } else {
                context.styles.text.dim
            };
            text_button(
                writer,
                pager.child(1),
                context.styles.shell.controls.button,
                "上一页",
                prev_style,
                command_action(context, prev_cmd),
            );
            let indicator = format!("{}/{}", page + 1, total_pages);
            writer.text_styled(pager.child(2), context.styles.text.dim, &indicator);
            let next_cmd = if page + 1 < total_pages {
                Command::TabOverflowNext
            } else {
                Command::Noop
            };
            let next_style = if page + 1 < total_pages {
                context.styles.text.body
            } else {
                context.styles.text.dim
            };
            text_button(
                writer,
                pager.child(3),
                context.styles.shell.controls.button,
                "下一页",
                next_style,
                command_action(context, next_cmd),
            );
        });
    }
}

/// Emits one muted section header inside a popup menu.
fn popup_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, label: &str) {
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, label);
    });
}

/// Emits one full-width clickable popup row with an icon and readable label.
fn popup_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: IconId,
    label: &str,
    action: kpui::prelude::BoundAction,
) {
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.icon(node.child(1), icon, context.styles.text.muted);
    writer.text_styled(node.child(2), context.styles.text.body, label);
    writer.end();
}
