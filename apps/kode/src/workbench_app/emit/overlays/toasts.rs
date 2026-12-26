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

/// Computes the bottom-right `(x, y)` origin for the floating toast stack so it paints above
/// editor/modal overlays without wrapping the viewport in a click-swallowing container (`#985`).
#[must_use]
pub(crate) fn toast_stack_origin(
    viewport_w: f32,
    viewport_h: f32,
    items: &[&NotificationItem],
    has_overflow: bool,
) -> (f32, f32) {
    let cards_h: f32 = items
        .iter()
        .map(|item| {
            let extra = if item.progress.is_some() { 18.0 } else { 0.0 }
                + if item.actions.is_empty() { 0.0 } else { 20.0 };
            56.0 + extra
        })
        .sum();
    let gaps_h = items.len().saturating_sub(1) as f32 * 8.0;
    let overflow_h = if has_overflow { 22.0 } else { 0.0 };
    // `controls.dialog` adds `18px` vertical padding (`36px` total); keep `38px` above statusbar.
    let est_h = (cards_h + gaps_h + overflow_h + 36.0).min((viewport_h - 50.0).max(56.0));
    let x = (viewport_w - TOAST_WIDTH_PX - 12.0).max(0.0);
    let y = (viewport_h - 38.0 - est_h).max(12.0);
    (x, y)
}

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
    let (x, y) = toast_stack_origin(
        context.viewport.width.0,
        context.viewport.height.0,
        &visible,
        overflow > 0,
    );
    // Anchor only the bottom-right card stack (NOT a full-viewport box!) so clicks outside the
    // toast cards pass straight through to the editor and modals while still painting on top.
    writer.begin_container(root, context.styles.shell.controls.dialog);
    let _ = kpui::kit::Anchored::apply_fixed_width(writer, x, y, TOAST_WIDTH_PX);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::services::notifications::NotificationRequest;

    #[test]
    fn toast_stack_origin_stays_bottom_right_and_never_covers_viewport() {
        let mut store = NotificationStore::new();
        for i in 0..5 {
            let _ = store.push(
                NotificationRequest {
                    progress_key: None,
                    severity: ToastSeverity::Info,
                    title: format!("T{i}"),
                    body: format!("Body {i}"),
                    progress: None,
                    actions: Vec::new(),
                    source: "test",
                },
                100 + i,
            );
        }
        let (visible, overflow) = store.visible_toasts();
        assert_eq!(visible.len(), 4);
        assert_eq!(overflow, 1);
        let (x, y) = toast_stack_origin(1280.0, 720.0, &visible, overflow > 0);
        // Must sit strictly in bottom-right, leaving editor/modal region untouched for hit-testing.
        assert!(x > 800.0 && (x + TOAST_WIDTH_PX) <= 1280.0, "unexpected x={x}");
        assert!(y > 300.0, "unexpected y={y}");
    }
}
