// @author kongweiguang

//! Left and right dock shells with independent 32px headers and real panel bodies.

mod commit;
mod explorer;
mod misc;
mod search;

use kpui::prelude::{IconId, SlotWriter};

use super::common::{RenderContext, command_action, icon_button, key};
use super::stripes::zone_raw;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{DockArea, PanelId};

/// Emits the 264px left dock only while its independent open state is set.
pub(crate) fn emit_left(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.shell.left.open {
        emit_dock(writer, context, DockArea::Left);
    }
}

/// Emits the 280px right dock only while its independent open state is set.
pub(crate) fn emit_right(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.shell.right.open {
        emit_dock(writer, context, DockArea::Right);
    }
}

/// Emits one side dock without sharing tab state with any other tool.
fn emit_dock(writer: &mut SlotWriter, context: &RenderContext<'_>, area: DockArea) {
    let dock = context.shell.dock(area);
    let (node, style) = match area {
        DockArea::Left => (key("kode/dock/left"), context.styles.shell.dock.left),
        DockArea::Right => (key("kode/dock/right"), context.styles.shell.dock.right),
        DockArea::Bottom => return,
    };
    writer.container(node, style, |writer| {
        emit_header(writer, context, dock.active);
        writer.container(node.child(1), context.styles.shell.dock.body, |writer| {
            emit_panel(writer, context, dock.active);
        });
    });
}

/// Emits a panel title and its tool set, including the exact five Project actions.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    let node = key("kode/dock/header");
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, panel.label());
        writer.container(
            node.child(2),
            context.styles.shell.frame.topbar_group,
            |writer| {
                if panel == PanelId::Project {
                    for (index, (icon, command)) in [
                        (IconId::NewFile, Command::NewFile),
                        (IconId::NewFolder, Command::NewFolder),
                        (IconId::Refresh, Command::RefreshExplorer),
                        (IconId::CollapseAll, Command::CollapseAllDirs),
                        (IconId::Locate, Command::LocateActiveFile),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        icon_button(
                            writer,
                            node.child(10 + index as u64),
                            context.styles.shell.controls.icon_button,
                            icon,
                            context.styles.text.muted,
                            command_action(context, command),
                        );
                    }
                }
                let zone = context.shell.placement(panel).zone;
                icon_button(
                    writer,
                    node.child(30),
                    context.styles.shell.controls.icon_button,
                    IconId::MoreVertical,
                    context.styles.text.muted,
                    context.routes.toggle_overflow.bind(zone_raw(zone)),
                );
            },
        );
    });
}

/// Routes the active side panel to its real controller-backed body.
fn emit_panel(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    match panel {
        PanelId::Project => explorer::emit(writer, context),
        PanelId::Search => search::emit(writer, context),
        PanelId::Commit => commit::emit(writer, context),
        PanelId::Git | PanelId::Terminal | PanelId::Problems | PanelId::Output => {
            super::bottom::emit_side_body(writer, context, panel);
        }
        PanelId::Outline | PanelId::Plugins | PanelId::Notifications | PanelId::Preview => {
            misc::emit(writer, context, panel);
        }
    }
}
