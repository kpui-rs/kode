// @author kongweiguang

//! Independent 3-pane bottom Git Log (28px 8-icon rail + refs tree + graph + details) and Console.

mod details_pane;
mod graph_pane;

use kode_git::GitRefKind;
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::common::{RenderContext, g3_action, icon_button, key};
use crate::workbench_app::messages::G3Command;

/// Emits the complete 3-pane Git Log workbench inside the bottom `Git` tool body.
pub(super) fn emit_log(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell.git_diff;
    let root = key("kode/git_log/root");
    writer.container(root, styles.log_root, |writer| {
        emit_vertical_rail(writer, context, root.child(1));
        writer.begin_container(root.child(2), styles.diff_divider_v);
        writer.end();
        if !context.shell.git_tree_collapsed {
            emit_refs_pane(writer, context, root.child(3));
            writer.begin_container(root.child(4), styles.diff_divider_v);
            writer.end();
        }
        graph_pane::emit(writer, context, root.child(5));
        writer.begin_container(root.child(6), styles.diff_divider_v);
        writer.end();
        details_pane::emit(writer, context, root.child(7));
    });
}

/// Emits the bounded, secret-redacted `Console` audit tab.
pub(super) fn emit_console(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell.git_diff;
    let root = key("kode/git_console/root");
    writer.container(root, styles.log_center_pane, |writer| {
        writer.container(root.child(1), styles.log_filter_bar, |writer| {
            writer.text_static(
                root.child(1).child(1),
                context.styles.text.muted,
                "Git Console (Redacted Audit Log)",
            );
            icon_button(
                writer,
                root.child(1).child(2),
                styles.diff_icon_btn,
                IconId::Trash,
                context.styles.text.muted,
                g3_action(context, G3Command::GitLogClearConsole),
            );
        });
        writer.begin_container(root.child(2), styles.diff_divider_h);
        writer.end();
        let entries = &context.view.git_log.console_entries;
        if entries.is_empty() {
            writer.text_static(
                root.child(3),
                context.styles.text.dim,
                "No Git commands recorded yet.",
            );
            return;
        }
        for entry in entries.iter().rev().take(60) {
            let row = root.child(100 + entry.op_id);
            writer.container(row, styles.log_row, |writer| {
                let code = entry
                    .exit_code
                    .map_or_else(|| "err".to_owned(), |c| format!("exit:{c}"));
                let line = format!(
                    "#{} [{}] {} ({}ms, {})",
                    entry.op_id, entry.repo_name, entry.command_label, entry.duration_ms, code
                );
                let style = if entry.exit_code == Some(0) {
                    context.styles.text.muted
                } else {
                    context.styles.text.warn
                };
                writer.text_styled(row.child(1), style, &line);
                if !entry.stderr_redacted.is_empty() {
                    writer.text_styled(
                        row.child(2),
                        context.styles.text.error,
                        &entry.stderr_redacted,
                    );
                }
            });
        }
    });
}

/// Emits the far-left 28px vertical 8-icon utility rail.
fn emit_vertical_rail(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let icons = [
        (IconId::CollapseAll, G3Command::GitLogToggleTreeCollapse),
        (IconId::GitBranch, G3Command::GitLogLocateHead),
        (IconId::Refresh, G3Command::GitLogRefresh),
        (IconId::GitPull, G3Command::GitLogFetch),
        (IconId::Search, G3Command::GitLogToggleFilterBar),
        (IconId::Sliders, G3Command::GitLogToggleOptions),
        (IconId::ExpandAll, G3Command::GitLogExpandAll),
        (IconId::Settings, G3Command::GitLogCollapseAll),
    ];
    writer.container(node, styles.log_rail, |writer| {
        for (idx, (icon, cmd)) in icons.iter().enumerate() {
            let active = (*cmd == G3Command::GitLogToggleTreeCollapse
                && context.shell.git_tree_collapsed)
                || (*cmd == G3Command::GitLogToggleFilterBar && context.shell.git_filter_bar_open)
                || (*cmd == G3Command::GitLogToggleOptions && context.shell.git_options_open);
            let btn_style = if active {
                styles.diff_icon_btn_active
            } else {
                styles.diff_icon_btn
            };
            let fg = if active {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            };
            icon_button(
                writer,
                node.child(idx as u64 + 1),
                btn_style,
                *icon,
                fg,
                g3_action(context, *cmd),
            );
        }
    });
}

/// Emits the searchable branch/tag tree pane (HEAD, Local, Remote, Tags with ahead/behind).
fn emit_refs_pane(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.container(node, styles.log_refs_pane, |writer| {
        let heading = format!("分支 / 标签 · {}", context.view.changes);
        writer.text_styled(node.child(1), context.styles.text.dim, &heading);
        let groups = [
            (GitRefKind::Head, "HEAD"),
            (GitRefKind::Local, "Local"),
            (GitRefKind::Remote, "Remote"),
            (GitRefKind::Tag, "Tags"),
        ];
        let mut group_id = 10_u64;
        for (kind, title) in groups {
            let items: Vec<(usize, &kode_git::GitRefEntry)> = data
                .refs
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.kind == kind)
                .collect();
            if items.is_empty() {
                continue;
            }
            writer.text_styled(node.child(group_id), context.styles.text.dim, title);
            group_id += 1;
            for (index, entry) in items.into_iter().take(12) {
                let row_node = node.child(100 + index as u64);
                let selected = data.filter.branch.as_deref() == Some(entry.name.as_str())
                    || (kind == GitRefKind::Head && data.filter.branch.is_none());
                let style = if selected {
                    styles.log_row_selected
                } else {
                    styles.log_row
                };
                writer.begin_container(row_node, style);
                writer.on_click(context.routes.git_log_select_branch.bind(index as u64));
                let icon = match kind {
                    GitRefKind::Tag => IconId::Tag,
                    _ => IconId::GitBranch,
                };
                writer.icon(row_node.child(1), icon, context.styles.text.muted);
                writer.text_styled(
                    row_node.child(2),
                    if entry.is_current {
                        context.styles.text.accent
                    } else {
                        context.styles.text.body
                    },
                    &entry.name,
                );
                if entry.ahead > 0 || entry.behind > 0 {
                    let diverge = format!("↑{} ↓{}", entry.ahead, entry.behind);
                    writer.text_styled(row_node.child(3), context.styles.text.dim, &diverge);
                }
                writer.end();
            }
        }
    });
}
