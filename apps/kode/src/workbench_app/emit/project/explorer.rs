// @author kongweiguang

//! Real Explorer tree rows with stable identities and file/directory click behavior.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, git_style, key};

/// Emits the current visible Explorer slice without touching the filesystem during emission.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/project/tree");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        if context.view.explorer_rows.is_empty() {
            writer.text_static(node.child(1), context.styles.text.dim, "No projected files");
        }
        for row in &context.view.explorer_rows {
            let directory = row.has_children;
            let path_id = context.intern(&row.path);
            let action = if directory {
                context.routes.toggle_dir.bind(path_id)
            } else {
                context.routes.open_file.bind(path_id)
            };
            let style = if row.selected {
                context.styles.shell.dock.tree_row_selected
            } else {
                context.styles.shell.dock.tree_row
            };
            writer.row(row.key, style, |writer| {
                writer.on_click(action);
                let indentation = "  ".repeat(usize::from(row.depth));
                writer.text_styled(node.child(1), context.styles.text.dim, &indentation);
                if directory {
                    let chevron = if row.expanded {
                        IconId::ChevronDown
                    } else {
                        IconId::ChevronRight
                    };
                    writer.icon(node.child(2), chevron, context.styles.text.dim);
                }
                let file_icon = if !directory {
                    IconId::File
                } else if row.expanded {
                    IconId::FolderOpen
                } else {
                    IconId::Folder
                };
                writer.icon(node.child(3), file_icon, context.styles.text.muted);
                writer.text_styled(node.child(4), context.styles.text.body, &row.label);
                if let Some(badge) = row.badge {
                    writer.text_static(node.child(5), git_style(context, row.status), badge);
                }
            });
        }
    });
}
