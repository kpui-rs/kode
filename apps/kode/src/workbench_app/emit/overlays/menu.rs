// @author kongweiguang

//! Stripe overflow menu with restore, hide, and Left/Right/Bottom reassignment actions.

use kpui::prelude::SlotWriter;

use super::super::common::{RenderContext, command_action, key, panel_action, text_button};
use super::super::stripes::zone_raw;
use crate::workbench_app::messages::{Command, pack_panel_area};
use crate::workbench_app::shell_state::{DockArea, PanelId};

/// Emits the current zone's complete panel list, including hidden and overflowed tools.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(zone) = context.shell.overflow_zone else {
        return;
    };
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
    parent: kpui::prelude::NodeKey,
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
