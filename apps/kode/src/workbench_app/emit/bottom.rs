// @author kongweiguang

//! Independent bottom tool window with per-tool headers and dynamic full-body mode.

pub(crate) mod git_log;
mod terminal;
pub(crate) use self::terminal::MAX_TERMINAL_VISIBLE_ROWS;

use kpui::prelude::{IconId, SlotWriter};

use super::common::{RenderContext, command_action, icon_button, key, text_button};
use super::stripes::zone_raw;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{DrawerMode, PanelId, split_bottom_tier};

/// Emits only the active bottom tool in split or full-body drawer mode.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let panel = context.shell.bottom.active;
    let style = if context.drawer == DrawerMode::FullBody {
        context.styles.shell.dock.full
    } else {
        let tier = split_bottom_tier(context.viewport.height.0, context.diff_toolbar);
        context.styles.shell.dock.bottom_tiers[tier]
    };
    let node = key("kode/bottom");
    writer.begin_container(node, style);
    if context.drawer == DrawerMode::Split
        && let Some(w10) = context.w10
    {
        let eff_h = w10
            .layout_prefs
            .effective_bottom_height(context.viewport.height.0, context.diff_toolbar);
        if let Some(ov) = crate::workbench_app::input::splitters::layout_override_fixed_h(eff_h) {
            writer.set_layout_override(ov);
        }
    }
    emit_header(writer, context, panel, node);
    writer.container(node.child(1), context.styles.shell.dock.body, |writer| {
        emit_body(writer, context, panel);
    });
    writer.end();
}

/// Emits a tool's own 32px header, never a shared cross-tool tab strip.
fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panel: PanelId,
    parent: kpui::prelude::NodeKey,
) {
    let node = parent.child(2);
    writer.container(node, context.styles.shell.dock.header, |writer| {
        emit_header_leading(writer, context, panel, node);
        emit_header_tools(writer, context, panel, node);
    });
}

/// Emits the tool title and only that tool's independent subtabs.
fn emit_header_leading(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panel: PanelId,
    parent: kpui::prelude::NodeKey,
) {
    writer.container(
        parent.child(1),
        context.styles.shell.frame.topbar_group,
        |writer| {
            writer.text_styled(parent.child(2), context.styles.text.title, panel.label());
            match panel {
                PanelId::Git => {
                    subtab(
                        writer,
                        context,
                        parent.child(3),
                        "日志",
                        !context.shell.git_console,
                        Command::GitLog,
                    );
                    subtab(
                        writer,
                        context,
                        parent.child(4),
                        "控制台",
                        context.shell.git_console,
                        Command::GitConsole,
                    );
                }
                PanelId::Problems => {
                    subtab(
                        writer,
                        context,
                        parent.child(3),
                        "当前文件",
                        !context.shell.problems_project,
                        Command::ProblemsCurrent,
                    );
                    subtab(
                        writer,
                        context,
                        parent.child(4),
                        "项目",
                        context.shell.problems_project,
                        Command::ProblemsProject,
                    );
                }
                _ => {}
            }
        },
    );
}

/// Emits full-body return, terminal lifecycle, and overflow tools.
fn emit_header_tools(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panel: PanelId,
    parent: kpui::prelude::NodeKey,
) {
    writer.container(
        parent.child(5),
        context.styles.shell.frame.topbar_group,
        |writer| {
            if context.drawer == DrawerMode::FullBody {
                let label = "返回编辑器";
                text_button(
                    writer,
                    parent.child(6),
                    context.styles.shell.controls.button_for(label, false),
                    label,
                    context.styles.text.body,
                    command_action(context, Command::ReturnToEditor),
                );
            }
            if panel == PanelId::Terminal {
                icon_button(
                    writer,
                    parent.child(7),
                    context.styles.shell.controls.icon_button,
                    IconId::Plus,
                    context.styles.text.muted,
                    command_action(context, Command::NewTerminal),
                );
                icon_button(
                    writer,
                    parent.child(8),
                    context.styles.shell.controls.icon_button,
                    IconId::Trash,
                    context.styles.text.muted,
                    command_action(context, Command::CloseTerminal),
                );
            }
            let zone = context.shell.placement(panel).zone;
            icon_button(
                writer,
                parent.child(9),
                context.styles.shell.controls.icon_button,
                IconId::MoreVertical,
                context.styles.text.muted,
                context.routes.toggle_overflow.bind(zone_raw(zone)),
            );
        },
    );
}

/// Emits one independent subtab with explicit idempotent activation commands.
fn subtab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    label: &str,
    active: bool,
    command: Command,
) {
    let style = context.styles.shell.controls.button_for(label, active);
    let foreground = if active {
        context.styles.text.white
    } else {
        context.styles.text.muted
    };
    text_button(
        writer,
        node,
        style,
        label,
        foreground,
        command_action(context, command),
    );
}

/// Emits the active terminal pane with the pre-registered fixed 49-style ANSI palette.
fn emit_terminal_panel(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    terminal::emit_with_extras(
        writer,
        context,
        &context.view.terminal,
        context.shell.active_input == crate::workbench_app::shell_state::ActiveInput::Terminal,
        command_action(context, Command::FocusTerminal),
        Some(context.routes.switch_terminal_session),
        terminal::TerminalEmitExtras {
            palette: Some(&context.styles.ansi_palette),
            selection: context.terminal_selection,
            context_menu_action: None,
        },
    );
}

/// Emits a bottom tool body, also reused when that tool is reassigned to a side dock.
pub(crate) fn emit_side_body(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    emit_body(writer, context, panel);
}

/// Routes body content without introducing shared header tabs or closing live sessions.
fn emit_body(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    let node = key("kode/bottom/body");
    writer.container(node, context.styles.shell.dock.body, |writer| match panel {
        PanelId::Git => {
            if context.shell.git_console {
                git_log::emit_console(writer, context);
            } else {
                git_log::emit_log(writer, context);
            }
        }
        PanelId::Terminal => emit_terminal_panel(writer, context),
        PanelId::Problems => {
            let (scope, counts_pair, items) = if context.shell.problems_project {
                (
                    "项目",
                    context.view.project_diagnostics,
                    &context.view.problems_project,
                )
            } else {
                (
                    "当前文件",
                    context.view.diagnostics,
                    &context.view.problems_current,
                )
            };
            let header = format!(
                "{scope} · {} errors · {} warnings",
                counts_pair.errors, counts_pair.warnings
            );
            writer.text_styled(node.child(1), context.styles.text.title, &header);
            if items.is_empty() {
                writer.text_static(
                    node.child(2),
                    context.styles.text.dim,
                    "当前范围内无诊断问题。",
                );
            } else {
                for (index, item) in items.iter().take(16).enumerate() {
                    let row = format!(
                        "{}:{} {} — {}",
                        item.path, item.line, item.column, item.message
                    );
                    let style = if item.is_error {
                        context.styles.text.error
                    } else {
                        context.styles.text.warn
                    };
                    let row_node = node.child(10 + index as u64);
                    writer.begin_container(row_node, context.styles.shell.dock.tree_row);
                    writer.on_click(context.routes.open_location.bind(context.intern_location(
                        &item.path,
                        item.line,
                        item.column,
                    )));
                    writer.text_styled(row_node.child(1), style, &row);
                    writer.end();
                }
            }
        }
        PanelId::Output => {
            writer.text_static(node.child(1), context.styles.text.title, "输出");
            writer.text_styled(
                node.child(2),
                context.styles.text.muted,
                context.view.preview_label,
            );
        }
        PanelId::Search => super::project::search::emit(writer, context),
        PanelId::Commit => super::project::commit::emit(writer, context),
        _ => {}
    });
}
