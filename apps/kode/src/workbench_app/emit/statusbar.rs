// @author kongweiguang

//! Branchless 26px statusbar with breadcrumb, diagnostics, cursor, and document metadata.

use kpui::prelude::{IconId, SlotWriter};

use super::common::{RenderContext, key, panel_action, spacer};
use crate::workbench_app::shell_state::PanelId;

/// Emits useful work state only; branch names and change counts are intentionally absent.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/statusbar");
    writer.container(node, context.styles.shell.frame.statusbar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.topbar_group,
            |writer| {
                if context.view.breadcrumb.is_empty() {
                    writer.text_static(node.child(2), context.styles.text.dim, "No file");
                } else {
                    writer.text_styled(
                        node.child(2),
                        context.styles.text.muted,
                        &context.view.breadcrumb,
                    );
                }
                diagnostic(
                    writer,
                    context,
                    node.child(3),
                    IconId::ErrorCircle,
                    context.view.diagnostics.errors,
                    context.styles.text.error,
                );
                diagnostic(
                    writer,
                    context,
                    node.child(4),
                    IconId::WarningTriangle,
                    context.view.diagnostics.warnings,
                    context.styles.text.warn,
                );
            },
        );
        spacer(writer, context, node.child(5));
        writer.container(
            node.child(6),
            context.styles.shell.frame.topbar_group,
            |writer| {
                let cursor = format!(
                    "Ln {}, Col {}",
                    context.view.cursor_line, context.view.cursor_column
                );
                writer.text_styled(node.child(7), context.styles.text.status, &cursor);
                metadata(writer, context, node.child(8), context.view.eol);
                metadata(writer, context, node.child(9), context.view.encoding);
                let indentation = format!("{} 空格", context.tab_spaces);
                metadata(writer, context, node.child(10), &indentation);
                metadata(writer, context, node.child(11), context.view.language);
                if let Some(mode) = context.view.vim_badge {
                    metadata(writer, context, node.child(12), mode);
                }
            },
        );
    });
}

/// Emits one diagnostic icon and count that opens the independent Problems tool.
fn diagnostic(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    icon: IconId,
    count: usize,
    foreground: kpui::prelude::StyleId,
) {
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    writer.on_click(panel_action(context, PanelId::Problems));
    writer.icon(node.child(1), icon, foreground);
    let label = count.to_string();
    writer.text_styled(node.child(2), foreground, &label);
    writer.end();
}

/// Emits one dot-separated trailing document metadata item.
fn metadata(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    value: &str,
) {
    writer.text_static(node.child(1), context.styles.text.dim, "·");
    writer.text_styled(node.child(2), context.styles.text.status, value);
}
