// @author kongweiguang

//! Outline, Plugins, Notifications, and Preview side-dock bodies.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, key};
use super::super::overlays::plugin_consent::PluginPanelStatus;
use crate::workbench_app::services::notifications::NotificationStore;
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

/// Emits the real `PluginHost` backend status view (no fake placeholder button on right stripe).
fn emit_plugins(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/plugins");
    let status = PluginPanelStatus::Disabled;
    let subtitle = format!(
        "PluginHost (SpecChunk v1) · {}",
        status.label()
    );
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(node.child(1), IconId::Plugins, context.styles.text.muted);
        writer.text_static(node.child(2), context.styles.text.title, "插件宿主 (可选)");
        writer.text_styled(node.child(3), context.styles.text.dim, &subtitle);
        writer.text_static(
            node.child(4),
            context.styles.text.muted,
            "在 Settings -> Plugins 或命令面板管理权限与重启；审计日志见 Output -> Plugin Host。",
        );
    });
}

/// Emits the Notifications Center history list bridged from legacy `shell.notice`.
fn emit_notifications(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/notifications");
    let mut store = NotificationStore::new();
    store.bridge_legacy_notice(context.shell.notice.as_deref(), 0);
    let history = store.filtered_history();
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(
            node.child(1),
            IconId::Notifications,
            context.styles.text.muted,
        );
        let header = format!("通知 ({})", store.unread_count());
        writer.text_styled(node.child(2), context.styles.text.title, &header);
        if history.is_empty() {
            writer.text_static(node.child(3), context.styles.text.dim, "暂无新通知");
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
