// @author kongweiguang
#![deny(unsafe_code)]

//! Structured notification history rows shared by the drawer overlay and side panel.

use crate::icons::KodeIcon;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis;
use crate::workbench_app::services::notifications::{NotificationItem, ToastSeverity};

/// Emits one structured history row shared by the drawer overlay and right Notifications panel.
pub(crate) fn emit_history_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    item: &NotificationItem,
    content_width_px: f32,
) {
    let icon_style = severity_icon_style(context, item.severity);
    writer.begin_container(row_node, context.styles.shell.controls.project_row);
    writer.a11y(SemanticRole::ListItem, &item.title);
    writer.icon_source(row_node.child(1), severity_icon(item.severity).source(), icon_style);
    let column = row_node.child(2);
    writer.begin_container(column, context.styles.shell.controls.project_text);
    let title = truncate_prefix_with_ellipsis(
        &item.title,
        content_width_px,
        crate::workbench_app::chrome::tokens::FONT_TITLE.0,
    );
    let body_font = crate::workbench_app::chrome::tokens::font_scale().base().0;
    let body = truncate_prefix_with_ellipsis(&item.body, content_width_px, body_font);
    let meta_source = format!("{} · {}", item.severity.label(), item.source);
    let meta_font = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    let meta = truncate_prefix_with_ellipsis(&meta_source, content_width_px, meta_font);
    writer.text_styled(column.child(1), context.styles.text.title, &title);
    if !item.body.is_empty() {
        writer.text_styled(column.child(2), context.styles.text.muted, &body);
    }
    writer.text_styled(column.child(3), context.styles.text.dim, &meta);
    writer.end();
    writer.end();
}

/// Maps severity to a crisp icon used by Toast cards and history rows.
pub(crate) const fn severity_icon(severity: ToastSeverity) -> KodeIcon {
    match severity {
        ToastSeverity::Info => KodeIcon::Info,
        ToastSeverity::Success => KodeIcon::Check,
        ToastSeverity::Warning => KodeIcon::WarningTriangle,
        ToastSeverity::Error => KodeIcon::ErrorCircle,
    }
}

/// Maps severity to the theme-driven foreground style used for its icon.
pub(crate) const fn severity_icon_style(
    context: &RenderContext<'_>,
    severity: ToastSeverity,
) -> kpui::prelude::StyleId {
    match severity {
        ToastSeverity::Info => context.styles.text.accent,
        ToastSeverity::Success => context.styles.text.git_a,
        ToastSeverity::Warning => context.styles.text.warn,
        ToastSeverity::Error => context.styles.text.error,
    }
}
