// @author kongweiguang

//! Ultra-clean 40px v7 topbar with no theme, sidebar, download, or Quick Open actions.

use kpui::prelude::{IconId, SlotWriter};

use super::common::{RenderContext, command_action, icon_button, key, panel_action, spacer};
use crate::workbench_app::messages::{Command, WindowAction};
use crate::workbench_app::shell_state::PanelId;

/// Emits the exact leading and trailing v7 topbar groups.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    writer.container(key("kode/topbar"), styles.frame.topbar, |writer| {
        writer.container(
            key("kode/topbar/left"),
            styles.frame.topbar_group,
            |writer| {
                icon_button(
                    writer,
                    key("kode/topbar/menu"),
                    styles.controls.icon_button,
                    IconId::Menu,
                    context.styles.text.muted,
                    command_action(context, Command::ToggleMenuPopup),
                );
                emit_project_pill(writer, context);
                if context.viewport.width.0 >= 560.0 {
                    emit_branch_pill(writer, context);
                }
            },
        );
        spacer(writer, context, key("kode/topbar/drag-space"));
        writer.container(
            key("kode/topbar/right"),
            styles.frame.topbar_group,
            |writer| {
                icon_button(
                    writer,
                    key("kode/topbar/search"),
                    styles.controls.icon_button,
                    IconId::Search,
                    context.styles.text.muted,
                    panel_action(context, PanelId::Search),
                );
                icon_button(
                    writer,
                    key("kode/topbar/settings"),
                    styles.controls.icon_button,
                    IconId::Settings,
                    context.styles.text.muted,
                    command_action(context, Command::ToggleSettings),
                );
                for (index, (icon, action)) in [
                    (IconId::WindowMinimize, WindowAction::Minimize),
                    (IconId::WindowMaximize, WindowAction::Maximize),
                    (IconId::WindowClose, WindowAction::Close),
                ]
                .into_iter()
                .enumerate()
                {
                    let button_style = if action == WindowAction::Close {
                        styles.controls.window_close_button
                    } else {
                        styles.controls.window_button
                    };
                    icon_button(
                        writer,
                        key("kode/topbar/window").child(index as u64),
                        button_style,
                        icon,
                        context.styles.text.muted,
                        context.routes.window_action.bind(action.raw()),
                    );
                }
            },
        );
    });
}

/// Emits the blue `[K]` badge, real project name, and project chevron when room allows.
fn emit_project_pill(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    let node = key("kode/topbar/project");
    writer.begin_container(node, styles.frame.topbar_group);
    writer.on_click(command_action(context, Command::ToggleProjectPopup));
    writer.begin_container(node.child(1), styles.controls.badge);
    writer.text_static(node.child(2), context.styles.text.white, "K");
    writer.end();
    if context.viewport.width.0 >= 440.0 {
        let title = if context.viewport.width.0 < 560.0 {
            truncate_chars(&context.view.title, 10)
        } else {
            context.view.title.clone()
        };
        writer.text_styled(node.child(3), context.styles.text.title, &title);
    }
    writer.icon(
        node.child(4),
        IconId::ChevronDown,
        context.styles.text.muted,
    );
    writer.end();
}

/// Truncates a label cleanly at Unicode scalar boundaries.
fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

/// Emits the live branch pill only when the viewport has enough horizontal room.
fn emit_branch_pill(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    let node = key("kode/topbar/branch");
    writer.begin_container(node, styles.frame.topbar_group);
    writer.on_click(command_action(context, Command::ToggleBranchPopup));
    writer.icon(node.child(1), IconId::GitBranch, context.styles.text.muted);
    writer.text_styled(
        node.child(2),
        context.styles.text.muted,
        &context.view.branch,
    );
    writer.icon(
        node.child(3),
        IconId::ChevronDown,
        context.styles.text.muted,
    );
    writer.end();
}
