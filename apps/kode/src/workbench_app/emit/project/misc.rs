// @author kongweiguang

//! Outline, Plugins, Notifications, and Preview side-dock bodies.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, key};
use crate::workbench_app::shell_state::PanelId;

/// Emits the selected miscellaneous side panel from live workbench state.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    match panel {
        PanelId::Outline => super::outline::emit_outline(writer, context),
        PanelId::Plugins => emit_plugins(writer, context),
        PanelId::Notifications => emit_notifications(writer, context),
        PanelId::Preview => emit_preview(writer, context),
        _ => {}
    }
}

/// Reports the trusted-extension boundary without inventing installed packages.
fn emit_plugins(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/plugins");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(node.child(1), IconId::Plugins, context.styles.text.muted);
        writer.text_static(node.child(2), context.styles.text.title, "可信扩展");
        writer.text_static(node.child(3), context.styles.text.dim, "暂未安装外部扩展");
    });
}

/// Shows the latest recoverable shell notice or a quiet empty state.
fn emit_notifications(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/notifications");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(
            node.child(1),
            IconId::Notifications,
            context.styles.text.muted,
        );
        if let Some(notice) = &context.shell.notice {
            writer.text_styled(node.child(2), context.styles.text.warn, notice);
        } else {
            writer.text_static(node.child(2), context.styles.text.dim, "暂无新通知");
        }
    });
}

/// Shows the existing preview router's active label.
fn emit_preview(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/preview-panel");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(node.child(1), IconId::Preview, context.styles.text.accent);
        writer.text_styled(
            node.child(2),
            context.styles.text.body,
            context.view.preview_label,
        );
    });
}
