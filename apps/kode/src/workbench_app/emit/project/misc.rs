// @author kongweiguang

//! Outline, Plugins, Notifications, and Preview side-dock bodies.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, key, text_button};
use crate::workbench_app::messages::feedback::FeedbackMsg;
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

/// Emits the live `PluginHost` state view wired to `RequestPluginEnable` consent flow.
fn emit_plugins(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/plugins");
    let plugin = &context.shell.plugin_gui;
    let subtitle = format!("{} v{} · {}", plugin.plugin_id, plugin.version, plugin.status.label());
    let fb = &context.routes.feedback;
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(node.child(1), IconId::Plugins, context.styles.text.muted);
        writer.text_static(node.child(2), context.styles.text.title, "插件宿主 (可选)");
        writer.text_styled(node.child(3), context.styles.text.dim, &subtitle);
        text_button(
            writer,
            node.child(4),
            context.styles.shell.controls.button_for("启用插件", true),
            "启用插件",
            context.styles.text.white,
            fb.bind(FeedbackMsg::RequestPluginEnable.encode()),
        );
        writer.text_static(
            node.child(5),
            context.styles.text.muted,
            "审计日志见 Output -> Plugin Host。",
        );
    });
}

/// Emits the persistent Notifications Center history list with Clear / Mark Read actions.
fn emit_notifications(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/notifications");
    let store = &context.shell.notifications;
    let history = store.filtered_history();
    let fb = &context.routes.feedback;
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.container(node.child(1), context.styles.shell.frame.topbar_group, |writer| {
            writer.icon(node.child(2), IconId::Notifications, context.styles.text.muted);
            let header = format!("通知 ({})", store.unread_count());
            writer.text_styled(node.child(3), context.styles.text.title, &header);
            text_button(
                writer,
                node.child(4),
                context.styles.shell.controls.button_for("已读", false),
                "已读",
                context.styles.text.muted,
                fb.bind(FeedbackMsg::MarkNotificationsRead.encode()),
            );
            text_button(
                writer,
                node.child(5),
                context.styles.shell.controls.button_for("清空", false),
                "清空",
                context.styles.text.muted,
                fb.bind(FeedbackMsg::ClearNotifications.encode()),
            );
        });
        if history.is_empty() {
            writer.text_static(node.child(6), context.styles.text.dim, "暂无新通知");
            return;
        }
        for (idx, item) in history.iter().enumerate() {
            let line = format!("[{}] {}: {}", item.severity.label(), item.source, item.body);
            writer.text_styled(node.child(10 + idx as u64), context.styles.text.warn, &line);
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
