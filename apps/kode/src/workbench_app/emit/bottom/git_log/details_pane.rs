// @author kongweiguang

//! Right Git Log pane: commit metadata ON TOP, collapsible folder tree with diffstat ON BOTTOM.

use kode_git::{CommitDetails, CommitFileTreeNode, DiffstatBlock};
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, g3_action, icon_button, spacer};
use crate::workbench_app::messages::G3Command;

/// Emits metadata on top and changed-files tree (`+N -M` + 5-block diffstat) on bottom.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.container(node, styles.log_details_pane, |writer| {
        let Some(details) = &data.selected_details else {
            writer.text_static(
                node.child(1),
                context.styles.text.dim,
                "Select a commit to inspect details.",
            );
            return;
        };
        emit_metadata_top(writer, context, details, node.child(2));
        writer.begin_container(node.child(3), styles.diff_divider_h);
        writer.end();
        emit_files_bottom(writer, context, details, node.child(4));
    });
}

/// Emits commit hash, full message, author, timestamp, selectable parents, and containing branches.
fn emit_metadata_top(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_meta_box, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &details.subject);
        if !details.body.is_empty() {
            writer.text_styled(node.child(2), context.styles.text.muted, &details.body);
        }
        let author_line = format!(
            "{} <{}> · {}",
            details.author, details.author_email, details.author_date
        );
        writer.text_styled(node.child(3), context.styles.text.dim, &author_line);
        let hash_line = format!("Hash: {}", details.short_oid);
        writer.text_styled(node.child(4), context.styles.text.dim, &hash_line);
        if !details.parents.is_empty() {
            writer.container(
                node.child(5),
                context.styles.shell.frame.fit_row,
                |writer| {
                    writer.text_static(node.child(5).child(1), context.styles.text.dim, "Parents:");
                    for (index, parent) in details.parents.iter().enumerate() {
                        let chip = node.child(5).child(10 + index as u64);
                        let active = index == details.selected_parent_index;
                        let chip_style = if active {
                            styles.log_chip_active
                        } else {
                            styles.log_chip
                        };
                        let short: String = parent.as_str().chars().take(7).collect();
                        writer.begin_container(chip, chip_style);
                        writer.on_click(context.routes.git_log_select_parent.bind(index as u64));
                        writer.text_styled(
                            chip.child(1),
                            if active {
                                context.styles.text.accent
                            } else {
                                context.styles.text.muted
                            },
                            &short,
                        );
                        writer.end();
                    }
                },
            );
        }
        if !details.containing_branches.is_empty() {
            let branches = details.containing_branches.join(", ");
            writer.text_styled(node.child(6), context.styles.text.accent, &branches);
        }
    });
}

/// Emits the tree/flat header toggle and collapsible changed-file rows with `+N -M` and 5-block bars.
fn emit_files_bottom(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.container(node, styles.log_files_box, |writer| {
        writer.container(node.child(1), styles.log_filter_bar, |writer| {
            let header = format!("{} 个文件变更", details.files.len());
            writer.text_styled(node.child(1).child(1), context.styles.text.muted, &header);
            spacer(writer, context, node.child(1).child(2));
            let mode_icon = if data.tree_mode {
                IconId::GroupByDir
            } else {
                IconId::ListFlat
            };
            icon_button(
                writer,
                node.child(1).child(3),
                styles.diff_icon_btn,
                mode_icon,
                context.styles.text.muted,
                g3_action(context, G3Command::GitLogToggleTreeFlat),
            );
        });
        for (row_idx, item) in data.file_nodes.iter().take(48).enumerate() {
            let row_node = node.child(100 + row_idx as u64);
            emit_file_tree_row(writer, context, details, item, row_node);
        }
    });
}

fn emit_file_tree_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    item: &CommitFileTreeNode,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_row);
    if item.is_dir {
        let dir_id = context.intern(&item.path);
        writer.on_click(context.routes.git_log_toggle_dir.bind(dir_id));
    } else if let Some(file_idx) = details.files.iter().position(|f| f.path == item.path) {
        writer.on_click(context.routes.git_log_open_file.bind(file_idx as u64));
    }
    let indent = "  ".repeat(item.depth.min(6));
    if !indent.is_empty() {
        writer.text_styled(node.child(1), context.styles.text.dim, &indent);
    }
    let icon = if item.is_dir {
        if item.collapsed {
            IconId::Folder
        } else {
            IconId::FolderOpen
        }
    } else {
        IconId::File
    };
    writer.icon(node.child(2), icon, context.styles.text.muted);
    if !item.status.is_empty() {
        let st_style = match item.status.as_str() {
            "A" => context.styles.text.git_a,
            "D" => context.styles.text.git_d,
            _ => context.styles.text.git_m,
        };
        writer.text_styled(node.child(3), st_style, &item.status);
    }
    writer.text_styled(node.child(4), context.styles.text.body, &item.label);
    spacer(writer, context, node.child(5));
    let add_text = format!("+{}", item.added);
    let del_text = format!("-{}", item.removed);
    writer.text_styled(node.child(6), context.styles.text.git_a, &add_text);
    writer.text_styled(node.child(7), context.styles.text.git_d, &del_text);
    emit_diffstat_bars(writer, context, item.bars, node.child(8));
    writer.end();
}

/// Emits the 5-block proportional diffstat bar beside each tree or flat file row.
fn emit_diffstat_bars(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    bars: [DiffstatBlock; 5],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        for (idx, block) in bars.iter().enumerate() {
            let block_style = match block {
                DiffstatBlock::Added => styles.log_stat_add,
                DiffstatBlock::Deleted => styles.log_stat_del,
                DiffstatBlock::Empty => styles.log_stat_empty,
            };
            writer.begin_container(node.child(idx as u64 + 1), block_style);
            writer.end();
        }
    });
}
