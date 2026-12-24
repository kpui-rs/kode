// @author kongweiguang

//! Outline, Plugins, Notifications, and Preview side-dock bodies.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, key};
use crate::workbench_app::shell_state::PanelId;

/// Emits the selected miscellaneous side panel from live workbench state.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    match panel {
        PanelId::Outline => emit_outline(writer, context),
        PanelId::Plugins => emit_plugins(writer, context),
        PanelId::Notifications => emit_notifications(writer, context),
        PanelId::Preview => emit_preview(writer, context),
        _ => {}
    }
}

/// Emits live local declarations and opens the active file from each row.
fn emit_outline(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/outline");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        if context.view.outline.is_empty() {
            writer.text_static(node.child(1), context.styles.text.dim, "No declarations");
        }
        for (index, symbol) in context.view.outline.iter().enumerate() {
            let row = node.child(2 + index as u64);
            writer.begin_container(row, context.styles.shell.dock.tree_row);
            if !context.view.active_path.is_empty() {
                writer.on_click(
                    context
                        .routes
                        .open_file
                        .bind(context.intern(&context.view.active_path)),
                );
            }
            writer.text_static(row.child(1), context.styles.syntax.function, symbol.kind);
            writer.text_styled(row.child(2), context.styles.text.body, &symbol.name);
            let line = format!(":{}", symbol.line);
            writer.text_styled(row.child(3), context.styles.text.dim, &line);
            writer.end();
        }
    });
}

/// Reports the trusted-extension boundary without inventing installed packages.
fn emit_plugins(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/plugins");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(node.child(1), IconId::Plugins, context.styles.text.muted);
        writer.text_static(
            node.child(2),
            context.styles.text.title,
            "Trusted Extensions",
        );
        writer.text_static(
            node.child(3),
            context.styles.text.dim,
            "No external plugins installed",
        );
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
            writer.text_static(
                node.child(2),
                context.styles.text.dim,
                "No new notifications",
            );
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
