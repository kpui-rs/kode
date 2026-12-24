// @author kongweiguang

//! Minimal live-Git Commit shell prepared for the Wave 5 WP-G2 transactions.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{
    RenderContext, command_action, git_style, icon_button, key, text_button,
};
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::CommitFileView;
use crate::workbench_app::shell_state::CommitGroup;

/// Emits the icon-only grouping bar, live changed files, and explicit commit stub footer.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/commit");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.dock.commit_bar,
            |writer| {
                writer.container(
                    node.child(2),
                    context.styles.shell.frame.topbar_group,
                    |writer| {
                        for (index, (icon, command)) in [
                            (IconId::GroupByStatus, Command::GroupByStatus),
                            (IconId::GroupByDir, Command::GroupByDir),
                            (IconId::ListFlat, Command::GroupByFlat),
                            (IconId::Refresh, Command::RefreshExplorer),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            icon_button(
                                writer,
                                node.child(3 + index as u64),
                                context.styles.shell.controls.icon_button,
                                icon,
                                context.styles.text.muted,
                                command_action(context, command),
                            );
                        }
                    },
                );
            },
        );
        writer.container(node.child(10), context.styles.shell.dock.body, |writer| {
            emit_files(writer, context, node.child(10));
        });
        writer.container(
            node.child(20),
            context.styles.shell.dock.commit_footer,
            |writer| {
                writer.begin_container(node.child(21), context.styles.shell.dock.input);
                writer.on_click(
                    context
                        .routes
                        .commit_message
                        .bind(context.intern(&context.shell.commit_message)),
                );
                if context.shell.commit_message.is_empty() {
                    writer.text_static(node.child(22), context.styles.text.dim, "提交信息…");
                } else {
                    writer.text_styled(
                        node.child(22),
                        context.styles.text.body,
                        &context.shell.commit_message,
                    );
                }
                writer.end();
                text_button(
                    writer,
                    node.child(23),
                    context.styles.shell.controls.button_primary,
                    "提交",
                    context.styles.text.white,
                    command_action(context, Command::CommitStub),
                );
            },
        );
    });
}

/// Emits live files sorted by the selected grouping without mutating Git state.
fn emit_files(writer: &mut SlotWriter, context: &RenderContext<'_>, node: kpui::prelude::NodeKey) {
    let mut files: Vec<(String, &CommitFileView)> = context
        .view
        .commit_files
        .iter()
        .map(|file| (group_key(context.shell.commit_group, file), file))
        .collect();
    files.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.path.cmp(&right.1.path))
    });
    if files.is_empty() {
        writer.text_static(node.child(1), context.styles.text.dim, "No changes");
    }
    let mut previous = String::new();
    for (index, (group, file)) in files.into_iter().enumerate() {
        if !group.is_empty() && group != previous {
            writer.text_styled(
                node.child(2 + index as u64),
                context.styles.text.dim,
                &group,
            );
            previous = group;
        }
        let row = node.child(100 + index as u64);
        writer.begin_container(row, context.styles.shell.dock.tree_row);
        writer.on_click(context.routes.open_file.bind(context.intern(&file.path)));
        writer.icon(row.child(1), IconId::File, context.styles.text.muted);
        writer.text_styled(row.child(2), context.styles.text.body, &file.path);
        writer.text_static(row.child(3), git_style(context, file.status), file.badge);
        writer.end();
    }
}

/// Returns the selected group title for one live changed file.
fn group_key(group: CommitGroup, file: &CommitFileView) -> String {
    match group {
        CommitGroup::Status => file.badge.to_string(),
        CommitGroup::Directory => file
            .path
            .rsplit_once('/')
            .map_or_else(|| "(root)".to_string(), |(parent, _)| parent.to_string()),
        CommitGroup::Flat => String::new(),
    }
}
