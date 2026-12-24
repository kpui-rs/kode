// @author kongweiguang

//! Outline, Plugins, Notifications, and Preview side-dock bodies.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, key, spacer};
use crate::workbench_app::shell_state::{ListViewport, PanelId, side_dock_visible_rows};

const OUTLINE_HEADER_OVERHEAD_PX: f32 = 40.0;
const OUTLINE_ROW_HEIGHT_PX: f32 = 24.0;
const OUTLINE_MAX_ROW_CHARS: usize = 28;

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

/// Emits viewport-bounded local declarations with clean kind spacing and right-aligned `:line`.
fn emit_outline(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/outline");
    let symbols = &context.view.outline;
    let visible_rows = side_dock_visible_rows(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        OUTLINE_HEADER_OVERHEAD_PX,
        OUTLINE_ROW_HEIGHT_PX,
    );
    let vp = ListViewport::new(
        context.shell.w6.scroll.outline,
        visible_rows,
        2,
        symbols.len(),
    );
    let range = vp.visible_range();
    let has_scroll = vp
        .scrollbar_thumb(visible_rows as f32 * OUTLINE_ROW_HEIGHT_PX)
        .is_some();

    writer.container(node, context.styles.shell.dock.body, |writer| {
        if symbols.is_empty() {
            writer.text_static(node.child(1), context.styles.text.dim, "当前文件无符号");
        }
        for (slot, symbol) in symbols[range].iter().enumerate() {
            let row = node.child(10 + slot as u64);
            let (kind_label, name_label, line_label) =
                format_outline_row_parts(symbol.kind, &symbol.name, symbol.line);
            writer.begin_container(row, context.styles.shell.dock.tree_row);
            if !context.view.active_path.is_empty() {
                writer.on_click(
                    context
                        .routes
                        .open_file
                        .bind(context.intern(&context.view.active_path)),
                );
            }
            writer.text_styled(row.child(1), context.styles.syntax.function, &kind_label);
            writer.text_styled(row.child(2), context.styles.text.body, &name_label);
            spacer(writer, context, row.child(3));
            writer.text_styled(row.child(4), context.styles.text.dim, &line_label);
            writer.end();
        }
        if has_scroll {
            writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
            writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
            writer.end();
            writer.end();
        }
    });
}

/// Formats `(kind_with_gap, truncated_name, line_suffix)` so `:line` stays inside the 280px dock.
fn format_outline_row_parts(kind: &str, name: &str, line: u64) -> (String, String, String) {
    let kind_label = format!("{kind} ");
    let line_label = format!(":{line}");
    let reserved = kind_label.chars().count() + line_label.chars().count() + 1;
    let max_name = OUTLINE_MAX_ROW_CHARS.saturating_sub(reserved).max(6);
    let name_label = truncate_chars(name, max_name);
    (kind_label, name_label, line_label)
}

/// Truncates a label cleanly at Unicode character boundaries with a trailing ellipsis.
fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

/// Reports the trusted-extension boundary without inventing installed packages.
fn emit_plugins(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/plugins");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(node.child(1), IconId::Plugins, context.styles.text.muted);
        writer.text_static(node.child(2), context.styles.text.title, "可信扩展");
        writer.text_static(node.child(3), context.styles.text.dim, "暂未安装外部扩展");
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
            writer.text_static(node.child(2), context.styles.text.dim, "暂无新通知");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_row_parts_add_kind_gap_and_truncate_long_names() {
        let (kind, name, line) = format_outline_row_parts("enum", "CliMode", 14);
        assert_eq!(kind, "enum ");
        assert_eq!(name, "CliMode");
        assert_eq!(line, ":14");

        let (kind_long, name_long, line_long) = format_outline_row_parts(
            "struct",
            "VeryLongWorkbenchSymbolNameExceedingDockWidth",
            1024,
        );
        assert_eq!(kind_long, "struct ");
        assert_eq!(line_long, ":1024");
        assert!(name_long.ends_with('…'));
        assert!(
            kind_long.chars().count() + name_long.chars().count() + line_long.chars().count()
                <= OUTLINE_MAX_ROW_CHARS
        );
    }
}
