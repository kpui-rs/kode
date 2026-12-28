// @author kongweiguang
#![deny(unsafe_code)]

//! Floating Toast cards (`420px`, max 4) and the `288px` Notifications Center drawer.
//!
//! Cards are real interactive overlay nodes with an absorbing `Noop` root binding so clicks
//! inside a Toast never fall through to editor, terminal, or modal controls beneath them.

mod drawer;
mod history;
mod layout;

pub(crate) use self::drawer::emit_notifications_drawer;
pub(crate) use self::history::emit_history_row;
pub(crate) use self::layout::max_history_rows;

use crate::icons::KodeIcon;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect, SemanticRole, SlotWriter};

use self::history::{severity_icon, severity_icon_style};
use self::layout::{
    TOAST_CLOSE_PX, TOAST_ICON_PX, TOAST_PAD_X_PX, TOAST_ROW_GAP_PX, ToastAnchor,
    modal_blocks_footer, toast_stack_layout,
};
use crate::workbench_app::emit::common::{RenderContext, text_button};
use crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::feedback::FeedbackMsg;
use crate::workbench_app::services::notifications::{NotificationItem, NotificationStore};
use crate::workbench_app::shell_state::{DrawerMode, split_bottom_height};

const TOAST_ROOT_KEY: NodeKey = NodeKey::from_str("kode/overlay/toasts");
pub(super) const DRAWER_ROOT_KEY: NodeKey = NodeKey::from_str("kode/overlay/notifications-drawer");
const TOAST_ACTION_LABEL_MAX_PX: f32 = 72.0;

/// Emits up to 4 stacked Toast cards at the smart floating anchor for the current layout.
pub(crate) fn emit_toasts(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    store: &NotificationStore,
) {
    let (visible, overflow) = store.visible_toasts();
    if visible.is_empty() {
        return;
    }
    let anchor = if modal_blocks_footer(context) {
        ToastAnchor::TopRight
    } else if context.drawer == DrawerMode::Hidden {
        ToastAnchor::BottomRight
    } else {
        ToastAnchor::AboveDrawer(split_bottom_height(
            context.viewport.height.0,
            context.diff_toolbar,
        ))
    };
    let layout = toast_stack_layout(
        context.viewport.width.0,
        context.viewport.height.0,
        &visible,
        overflow > 0,
        anchor,
    );
    let fb = &context.routes.feedback;
    writer.begin_container(TOAST_ROOT_KEY, context.styles.shell.settings.grid_col);
    writer.on_click(fb.bind(FeedbackMsg::Noop.encode()));
    let _ = kpui::kit::Anchored::apply_fixed_width(writer, layout.x, layout.y, layout.width);
    for (idx, item) in visible.iter().enumerate() {
        emit_toast_card(
            writer,
            context,
            TOAST_ROOT_KEY.child(10 + idx as u64),
            item,
            layout.width,
        );
    }
    if overflow > 0 {
        let label = crate::workbench_app::i18n::tr_args(
            "common-toast-overflow",
            &[("count", kode_core::i18n::ArgValue::Int(overflow as i64))],
        );
        text_button(
            writer,
            TOAST_ROOT_KEY.child(90),
            context.styles.shell.frame.fit_row,
            &label,
            context.styles.text.accent,
            fb.bind(FeedbackMsg::ToggleNotificationsDrawer.encode()),
        );
    }
    writer.end();
}

/// Emits one interactive Toast card with severity icon, close button, and clickable actions.
fn emit_toast_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    item: &NotificationItem,
    card_width: f32,
) {
    let icon_style = severity_icon_style(context, item.severity);
    let content_width =
        (card_width - TOAST_PAD_X_PX - 2.0 * TOAST_ROW_GAP_PX - TOAST_ICON_PX - TOAST_CLOSE_PX)
            .max(40.0);
    let title = truncate_prefix_with_ellipsis(
        &item.title,
        content_width,
        crate::workbench_app::chrome::tokens::FONT_TITLE.0,
    );
    let body_font = crate::workbench_app::chrome::tokens::font_scale().base().0;
    let body = truncate_prefix_with_ellipsis(&item.body, content_width, body_font);
    let fb = &context.routes.feedback;
    writer.begin_container(node, context.styles.shell.controls.toast_card);
    writer.on_click(fb.bind(FeedbackMsg::Noop.encode()));
    writer.a11y(SemanticRole::Region, &title);
    writer.icon_source(node.child(1), severity_icon(item.severity).source(), icon_style);
    let content = node.child(2);
    writer.begin_container(content, context.styles.shell.controls.project_text);
    writer.text_styled(content.child(1), context.styles.text.title, &title);
    if !item.body.is_empty() {
        writer.text_styled(content.child(2), context.styles.text.muted, &body);
    }
    if let Some(progress) = item.progress {
        let pct = format!("{}%", (progress.clamp(0.0, 1.0) * 100.0).round() as u32);
        writer.text_styled(content.child(3), context.styles.text.dim, &pct);
    }
    if !item.actions.is_empty() {
        let actions = content.child(4);
        writer.begin_container(actions, context.styles.shell.frame.fit_row);
        for (idx, action) in item.actions.iter().enumerate() {
            let action_node = actions.child(1 + idx as u64);
            let label = truncate_prefix_with_ellipsis(
                &action.label,
                TOAST_ACTION_LABEL_MAX_PX,
                crate::workbench_app::chrome::tokens::font_scale().sm().0,
            );
            let button_style = context
                .styles
                .shell
                .controls
                .button_for(&label, action.primary);
            let label_style = if action.primary {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            let bound = fb.bind(
                FeedbackMsg::InvokeToastAction {
                    toast_id: item.id,
                    action_index: idx as u8,
                }
                .encode(),
            );
            text_button(
                writer,
                action_node,
                button_style,
                &label,
                label_style,
                bound,
            );
        }
        writer.end();
    }
    writer.end();
    let close = node.child(3);
    writer.begin_container(close, context.styles.shell.controls.icon_button);
    writer.on_click(fb.bind(FeedbackMsg::DismissToast(item.id).encode()));
    writer.a11y(SemanticRole::Button, &dismiss_label(item));
    writer.icon_source(close.child(1), KodeIcon::Close.source(), context.styles.text.muted);
    writer.end();
    writer.end();
}

/// Returns the localized accessible label for a Toast close button.
fn dismiss_label(item: &NotificationItem) -> String {
    crate::workbench_app::i18n::tr_args(
        "statusbar-a11y-dismiss-notice",
        &[("label", kode_core::i18n::ArgValue::Str(&item.title))],
    )
}

/// Reports whether `pt` lies inside `rect` using half-open bounds.
fn point_in_rect(rect: Rect<Px>, pt: Point<Px>) -> bool {
    pt.x.0 >= rect.origin.x.0
        && pt.x.0 < rect.origin.x.0 + rect.size.width.0
        && pt.y.0 >= rect.origin.y.0
        && pt.y.0 < rect.origin.y.0 + rect.size.height.0
}

/// Reports whether `pt` hits a Toast stack node or the Notifications drawer overlay.
pub(crate) fn pointer_over_notification_overlay(ctx: &EventCtx<'_>, pt: Point<Px>) -> bool {
    let Some(hit) = ctx.hit_test(pt) else {
        return false;
    };
    let is_overlay = |key: LocalNodeKey| {
        key == LocalNodeKey::semantic(TOAST_ROOT_KEY)
            || key == LocalNodeKey::semantic(DRAWER_ROOT_KEY)
    };
    is_overlay(hit.local_key())
        || ctx
            .ancestors(hit)
            .any(|ancestor| is_overlay(ancestor.local_key()))
}

/// Reports whether `pt` lies inside the open Notifications drawer panel bounds.
pub(crate) fn pointer_inside_drawer(ctx: &EventCtx<'_>, pt: Point<Px>) -> bool {
    ctx.node_bounds(LocalNodeKey::semantic(DRAWER_ROOT_KEY))
        .is_some_and(|rect| point_in_rect(rect, pt))
}

/// Updates hovered Toast identity from committed card bounds and pauses/resumes expiry.
pub(crate) fn update_hovered_toast(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    now_ms: u64,
) -> bool {
    let hovered = {
        let (visible, _) = state.shell.notifications.visible_toasts();
        let mut found = None;
        for (idx, item) in visible.iter().enumerate() {
            let key = LocalNodeKey::semantic(TOAST_ROOT_KEY.child(10 + idx as u64));
            if let Some(bounds) = ctx.node_bounds(key)
                && point_in_rect(bounds, pt)
            {
                found = Some(item.id);
                break;
            }
        }
        found
    };
    state.shell.notifications.update_hover(hovered, now_ms)
}

#[cfg(test)]
#[path = "toasts/lifecycle_tests.rs"]
mod lifecycle_tests;

#[cfg(test)]
#[path = "toasts/runtime_tests.rs"]
mod runtime_tests;
