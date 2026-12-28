// @author kongweiguang
#![deny(unsafe_code)]

//! Top-anchored `288px` Notifications Center drawer overlay.

use crate::icons::KodeIcon;
use kpui::prelude::{SemanticRole, SlotWriter};

use super::DRAWER_ROOT_KEY;
use super::history::emit_history_row;
use super::layout::{NotificationDrawerLayout, max_history_rows, notification_drawer_layout};
use crate::workbench_app::emit::common::{RenderContext, text_button};
use crate::workbench_app::messages::feedback::FeedbackMsg;
use crate::workbench_app::services::notifications::NotificationStore;

/// Emits the `288px` Notifications Center drawer with a top header, toolbar, and history list.
pub(crate) fn emit_notifications_drawer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    store: &NotificationStore,
) {
    if !store.drawer_open {
        return;
    }
    let layout = notification_drawer_layout(context.viewport.width.0, context.viewport.height.0);
    let fb = &context.routes.feedback;
    writer.begin_container(DRAWER_ROOT_KEY, context.styles.shell.controls.menu);
    writer.on_click(fb.bind(FeedbackMsg::Noop.encode()));
    writer.a11y(
        SemanticRole::Dialog,
        &crate::workbench_app::i18n::tr("common-panel-notifications"),
    );
    let _ = kpui::kit::Anchored::apply_box(writer, layout.x, layout.y, layout.width, layout.height);
    emit_drawer_header(writer, context, store);
    emit_drawer_toolbar(writer, context);
    writer.begin_container(
        DRAWER_ROOT_KEY.child(7),
        context.styles.shell.controls.menu_separator,
    );
    writer.end();
    emit_drawer_list(writer, context, store, &layout);
    writer.end();
}

/// Emits the drawer title and close button row anchored at the top of the panel.
fn emit_drawer_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    store: &NotificationStore,
) {
    let fb = &context.routes.feedback;
    let header = crate::workbench_app::i18n::tr_args(
        "common-notif-center-header",
        &[(
            "count",
            kode_core::i18n::ArgValue::Int(store.unread_count() as i64),
        )],
    );
    let header_row = DRAWER_ROOT_KEY.child(1);
    writer.begin_container(header_row, context.styles.shell.settings.setting_row);
    writer.text_styled(DRAWER_ROOT_KEY.child(2), context.styles.text.title, &header);
    let close = DRAWER_ROOT_KEY.child(3);
    writer.begin_container(close, context.styles.shell.controls.icon_button);
    writer.on_click(fb.bind(FeedbackMsg::CloseNotificationsDrawer.encode()));
    writer.a11y(
        SemanticRole::Button,
        &crate::workbench_app::i18n::tr("common-close"),
    );
    writer.icon_source(close.child(1), KodeIcon::Close.source(), context.styles.text.muted);
    writer.end();
    writer.end();
}

/// Emits the Mark Read / Clear toolbar directly beneath the drawer header.
fn emit_drawer_toolbar(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let fb = &context.routes.feedback;
    let toolbar = DRAWER_ROOT_KEY.child(4);
    writer.begin_container(toolbar, context.styles.shell.frame.fit_row);
    let mark_lbl = crate::workbench_app::i18n::tr("common-notif-mark-read");
    let clear_lbl = crate::workbench_app::i18n::tr("common-notif-clear");
    text_button(
        writer,
        DRAWER_ROOT_KEY.child(5),
        context.styles.shell.controls.button_for(&mark_lbl, false),
        &mark_lbl,
        context.styles.text.body,
        fb.bind(FeedbackMsg::MarkNotificationsRead.encode()),
    );
    text_button(
        writer,
        DRAWER_ROOT_KEY.child(6),
        context.styles.shell.controls.button_for(&clear_lbl, false),
        &clear_lbl,
        context.styles.text.body,
        fb.bind(FeedbackMsg::ClearNotifications.encode()),
    );
    writer.end();
}

/// Emits the clipped history list with an empty state and bounded visible rows.
fn emit_drawer_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    store: &NotificationStore,
    layout: &NotificationDrawerLayout,
) {
    let list = DRAWER_ROOT_KEY.child(9);
    writer.begin_container(list, context.styles.shell.dock.body);
    let items = store.filtered_history();
    if items.is_empty() {
        let empty_row = DRAWER_ROOT_KEY.child(8);
        writer.begin_container(empty_row, context.styles.shell.settings.setting_row);
        let empty = crate::workbench_app::i18n::tr("common-notif-history-empty");
        writer.text_styled(empty_row.child(1), context.styles.text.dim, &empty);
    } else {
        let max_rows = max_history_rows(layout.list_height);
        let content_width = (layout.width - 54.0).max(80.0);
        for (idx, item) in items.iter().take(max_rows).enumerate() {
            emit_history_row(
                writer,
                context,
                list.child(100 + idx as u64),
                item,
                content_width,
            );
        }
        if items.len() > max_rows {
            let label = crate::workbench_app::i18n::tr_args(
                "common-toast-overflow",
                &[(
                    "count",
                    kode_core::i18n::ArgValue::Int((items.len() - max_rows) as i64),
                )],
            );
            writer.text_styled(list.child(90), context.styles.text.dim, &label);
        }
    }
    writer.end();
}
