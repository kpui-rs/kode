// @author kongweiguang

//! Outline, Plugins, Notifications, and Preview side-dock bodies.

use crate::icons::KodeIcon;
use kpui::prelude::SlotWriter;

use super::super::common::{RenderContext, key, text_button};
use crate::workbench_app::emit::overlays::toasts::{emit_history_row, max_history_rows};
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
    let subtitle = format!(
        "{} v{} · {}",
        plugin.plugin_id,
        plugin.version,
        plugin.status.label()
    );
    let fb = &context.routes.feedback;
    writer.container(node, context.styles.shell.dock.body, |writer| {
        let title = crate::workbench_app::i18n::tr("common-plugins-host-title");
        let enable_label = crate::workbench_app::i18n::tr("common-plugins-enable");
        let audit_hint = crate::workbench_app::i18n::tr("common-plugins-audit-hint");
        writer.icon_source(node.child(1), KodeIcon::Plugins.source(), context.styles.text.muted);
        writer.text_styled(node.child(2), context.styles.text.title, &title);
        writer.text_styled(node.child(3), context.styles.text.dim, &subtitle);
        text_button(
            writer,
            node.child(4),
            context
                .styles
                .shell
                .controls
                .button_for(&enable_label, true),
            &enable_label,
            context.styles.text.white,
            fb.bind(FeedbackMsg::RequestPluginEnable.encode()),
        );
        writer.text_styled(node.child(5), context.styles.text.muted, &audit_hint);
    });
}

/// Emits the persistent Notifications Center history list with Clear / Mark Read actions.
///
/// The surrounding dock header already renders the panel title and unread count, so this
/// body intentionally omits a second header to avoid the duplicated `Notifications` label.
/// The toolbar stays anchored above the independently scrolling history list.
fn emit_notifications(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/notifications");
    let store = &context.shell.notifications;
    let history = store.filtered_history();
    let fb = &context.routes.feedback;
    writer.container(node, context.styles.shell.dock.body, |writer| {
        let toolbar = node.child(2);
        writer.begin_container(toolbar, context.styles.shell.frame.fit_row);
        let mark_read = crate::workbench_app::i18n::tr("common-notif-mark-read");
        let clear_label = crate::workbench_app::i18n::tr("common-notif-clear");
        text_button(
            writer,
            toolbar.child(1),
            context.styles.shell.controls.button_for(&mark_read, false),
            &mark_read,
            context.styles.text.body,
            fb.bind(FeedbackMsg::MarkNotificationsRead.encode()),
        );
        text_button(
            writer,
            toolbar.child(2),
            context
                .styles
                .shell
                .controls
                .button_for(&clear_label, false),
            &clear_label,
            context.styles.text.body,
            fb.bind(FeedbackMsg::ClearNotifications.encode()),
        );
        writer.end();
        let list = node.child(3);
        writer.begin_container(list, context.styles.shell.settings.setting_text_col);
        if history.is_empty() {
            let empty = crate::workbench_app::i18n::tr("common-notif-empty");
            writer.text_styled(node.child(6), context.styles.text.dim, &empty);
        } else {
            let available_h = (context.viewport.height.0 - 150.0).max(80.0);
            let max_rows = max_history_rows(available_h);
            let content_width = (crate::workbench_app::chrome::tokens::RIGHT_DOCK - 54.0).max(80.0);
            for (idx, item) in history.iter().take(max_rows).enumerate() {
                emit_history_row(
                    writer,
                    context,
                    list.child(10 + idx as u64),
                    item,
                    content_width,
                );
            }
        }
        writer.end();
    });
}

/// Shows the existing preview router's active label.
fn emit_preview(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/preview-panel");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon_source(node.child(1), KodeIcon::Preview.source(), context.styles.text.accent);
        writer.text_styled(
            node.child(2),
            context.styles.text.body,
            context.view.preview_label,
        );
    });
}
