// @author kongweiguang

//! Native in-window close confirmation for all four veto blocker categories.

use kpui::prelude::SlotWriter;

use super::super::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::messages::Command;

/// Emits the retained close report without destroying buffers or terminal sessions.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(close) = &context.view.close else {
        return;
    };
    let scrim = key("kode/close/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(command_action(context, Command::Noop));
    let dialog = key("kode/close/dialog");
    writer.begin_container(dialog, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    writer.text_static(dialog.child(1), context.styles.text.title, "关闭 Kode?");
    writer.text_static(
        dialog.child(2),
        context.styles.text.muted,
        "以下阻止项需要确认：",
    );
    for (index, category) in close.categories.iter().enumerate() {
        let node = dialog.child(10 + index as u64);
        writer.container(node, context.styles.shell.dock.body, |writer| {
            let heading = format!("{} · {} 项", category.label, category.count);
            writer.text_styled(node.child(1), context.styles.text.body, &heading);
            if category.details.is_empty() {
                writer.text_static(node.child(2), context.styles.text.dim, "无");
            }
            for (detail_index, detail) in category.details.iter().enumerate() {
                writer.text_styled(
                    node.child(3 + detail_index as u64),
                    context.styles.text.dim,
                    detail,
                );
            }
        });
    }
    writer.container(
        dialog.child(30),
        context.styles.shell.frame.topbar_group,
        |writer| {
            text_button(
                writer,
                dialog.child(31),
                context.styles.shell.controls.button_primary,
                "保存 / 批准关闭",
                context.styles.text.white,
                command_action(context, Command::SaveAndApproveClose),
            );
            text_button(
                writer,
                dialog.child(32),
                context.styles.shell.controls.button,
                "取消",
                context.styles.text.body,
                command_action(context, Command::CloseVetoCancel),
            );
        },
    );
    writer.end();
    writer.end();
}
