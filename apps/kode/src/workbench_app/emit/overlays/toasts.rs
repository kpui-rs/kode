// @author kongweiguang
#![deny(unsafe_code)]

//! Right-top stacked Toast notifications (`420px`, max 4) and `288px` Notifications Center drawer.
//!
//! Uses a transparent `FitContent` card (`controls.popup_anchor_stripe_right` / `controls.menu`)
//! instead of an opaque `dock.body` container so underlying top/left/status chrome is never wiped.

use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::services::notifications::{
    NotificationItem, NotificationStore, ToastSeverity,
};

pub(crate) use crate::workbench_app::chrome::tokens::{
    NOTIFICATION_DRAWER_WIDTH_PX as DRAWER_WIDTH_PX, TOAST_WIDTH_PX,
};

/// Emits up to 4 stacked Toast cards pinned to bottom-right above the `26px` statusbar.
pub(crate) fn emit_toasts(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    store: &NotificationStore,
) {
    let (visible, overflow) = store.visible_toasts();
    if visible.is_empty() {
        return;
    }
    let root = key("kode/overlay/toasts");
    writer.begin_container(root, context.styles.shell.controls.toast_anchor);
    // Hoist the toast stack into deferred overlays after editor & modal layers so scrollbar
    // thumbs and rulers never cut across Notification toast cards (`BUG-P76-OVERLAY-ZORDER-BLEED`).
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    let card_stack = root.child(1);
    writer.begin_container(card_stack, context.styles.shell.controls.dialog);
    if let Some(ov) = layout_override_fixed_w(TOAST_WIDTH_PX) {
        writer.set_layout_override(ov);
    }
    for (idx, item) in visible.iter().enumerate() {
        emit_toast_card(writer, context, root.child(10 + idx as u64), item);
    }
    if overflow > 0 {
        let label = crate::workbench_app::i18n::tr_args(
            "common-toast-overflow",
            &[("count", kode_core::i18n::ArgValue::Int(overflow as i64))],
        );
        writer.text_styled(root.child(90), context.styles.text.accent, &label);
    }
    writer.end();
    writer.end();
}

/// Emits the `288px` Notifications Center history drawer anchored along the right edge.
pub(crate) fn emit_notifications_drawer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    store: &NotificationStore,
) {
    if !store.drawer_open {
        return;
    }
    let root = key("kode/overlay/notifications-drawer");
    writer.container(
        root,
        context.styles.shell.controls.popup_anchor_stripe_right,
        |writer| {
            let panel = root.child(1);
            writer.begin_container(panel, context.styles.shell.controls.menu);
            if let Some(ov) = layout_override_fixed_w(DRAWER_WIDTH_PX) {
                writer.set_layout_override(ov);
            }
            let unread = store.unread_count();
            let header = crate::workbench_app::i18n::tr_args(
                "common-notif-center-header",
                &[("count", kode_core::i18n::ArgValue::Int(unread as i64))],
            );
            writer.text_styled(root.child(2), context.styles.text.title, &header);
            let fb = &context.routes.feedback;
            let mark_lbl = crate::workbench_app::i18n::tr("common-notif-mark-read");
            let clear_lbl = crate::workbench_app::i18n::tr("common-notif-clear");
            writer.container(root.child(4), context.styles.shell.frame.fit_row, |writer| {
                crate::workbench_app::emit::common::text_button(
                    writer,
                    root.child(5),
                    context.styles.shell.controls.button_for(&mark_lbl, false),
                    &mark_lbl,
                    context.styles.text.muted,
                    fb.bind(crate::workbench_app::messages::feedback::FeedbackMsg::MarkNotificationsRead.encode()),
                );
                crate::workbench_app::emit::common::text_button(
                    writer,
                    root.child(6),
                    context.styles.shell.controls.button_for(&clear_lbl, false),
                    &clear_lbl,
                    context.styles.text.muted,
                    fb.bind(crate::workbench_app::messages::feedback::FeedbackMsg::ClearNotifications.encode()),
                );
            });
            let items = store.filtered_history();
            if items.is_empty() {
                let empty = crate::workbench_app::i18n::tr("common-notif-history-empty");
                writer.text_styled(root.child(3), context.styles.text.dim, &empty);
            } else {
                for (idx, item) in items.iter().enumerate() {
                    let row = root.child(10 + idx as u64);
                    let style = severity_text_style(context, item.severity);
                    let line = format!(
                        "[{}] [{}] {}: {}",
                        item.severity.label(),
                        item.source,
                        item.title,
                        item.body
                    );
                    writer.text_styled(row, style, &line);
                }
            }
            writer.end();
        },
    );
}

fn emit_toast_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    item: &NotificationItem,
) {
    let style = severity_text_style(context, item.severity);
    writer.container(node, context.styles.shell.controls.toast_card, |writer| {
        writer.text_styled(node.child(1), style, &item.title);
        writer.text_styled(node.child(2), context.styles.text.muted, &item.body);
        if let Some(progress) = item.progress {
            let pct = format!("{}%", (progress.clamp(0.0, 1.0) * 100.0).round() as u32);
            writer.text_styled(node.child(3), context.styles.text.dim, &pct);
        }
        for (idx, action) in item.actions.iter().enumerate() {
            writer.text_styled(
                node.child(10 + idx as u64),
                context.styles.text.accent,
                &action.label,
            );
        }
    });
}

fn severity_text_style(
    context: &RenderContext<'_>,
    severity: ToastSeverity,
) -> kpui::prelude::StyleId {
    match severity {
        ToastSeverity::Info => context.styles.text.accent,
        ToastSeverity::Success => context.styles.text.body,
        ToastSeverity::Warning => context.styles.text.warn,
        ToastSeverity::Error => context.styles.text.error,
    }
}
