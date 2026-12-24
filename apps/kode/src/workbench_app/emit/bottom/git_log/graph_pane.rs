// @author kongweiguang

//! Center Git Log pane: full filter bar + paginated commit rows with lane-colored graph dots.

use kode_git::GitLogCommit;
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, g3_action, icon_button, spacer};
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::messages::G3Command;

const MAX_VISIBLE_COMMITS: usize = GitLogController::MAX_VISIBLE_GRAPH_COMMITS;

/// Emits the center commit graph pane with filter controls and pinned pagination footer.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let start = data
        .graph_scroll_offset
        .min(data.commits.len().saturating_sub(1));
    writer.container(node, styles.log_center_pane, |writer| {
        if context.shell.git_filter_bar_open {
            emit_filter_bar(writer, context, node.child(1));
            writer.begin_container(node.child(2), styles.diff_divider_h);
            writer.end();
        }
        if !data.available {
            writer.text_static(
                node.child(3),
                context.styles.text.dim,
                "Open a Git repository to inspect history.",
            );
            return;
        }
        if data.commits.is_empty() {
            writer.text_static(
                node.child(4),
                context.styles.text.dim,
                "No commits match the active filter.",
            );
        } else {
            let rows = node.child(20);
            writer.container(rows, styles.log_center_pane, |writer| {
                for commit in data.commits.iter().skip(start).take(MAX_VISIBLE_COMMITS) {
                    emit_commit_row(
                        writer,
                        context,
                        commit,
                        rows.child(100 + commit.handle.raw()),
                    );
                }
            });
        }
        let end = (start + MAX_VISIBLE_COMMITS).min(data.commits.len());
        if start > 0 || end < data.commits.len() || data.has_more {
            emit_pagination_footer(writer, context, start, end, node.child(21));
        }
    });
}

fn emit_pagination_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    start: usize,
    end: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.container(node, styles.diff_fold_bar, |writer| {
        if start > 0 {
            let prev = node.child(1);
            writer.begin_container(prev, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogGraphPageUp));
            writer.text_static(prev.child(1), context.styles.text.accent, "Prev Commits");
            writer.end();
        }
        if end < data.commits.len() {
            let next = node.child(2);
            writer.begin_container(next, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogGraphPageDown));
            writer.text_static(next.child(1), context.styles.text.accent, "Next Commits");
            writer.end();
        }
        if data.has_more {
            let more = node.child(3);
            writer.begin_container(more, styles.diff_fold_bar);
            writer.on_click(g3_action(context, G3Command::GitLogLoadMore));
            writer.text_static(more.child(1), context.styles.text.accent, "加载更多提交…");
            writer.end();
        }
    });
}

fn emit_filter_bar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let filter = &context.view.git_log.filter;
    writer.container(node, styles.log_filter_bar, |writer| {
        writer.icon(node.child(1), IconId::Search, context.styles.text.muted);
        let query_label = if filter.query.trim().is_empty() {
            "Text or hash"
        } else {
            filter.query.as_str()
        };
        writer.text_styled(node.child(2), context.styles.text.dim, query_label);
        chip_toggle(
            writer,
            context,
            node.child(3),
            ".*",
            filter.regex,
            G3Command::GitLogToggleRegex,
        );
        chip_toggle(
            writer,
            context,
            node.child(4),
            "Cc",
            filter.case_sensitive,
            G3Command::GitLogToggleCase,
        );
        let branch = filter.branch.as_deref().unwrap_or("All");
        writer.container(node.child(5), styles.log_chip, |writer| {
            writer.text_styled(node.child(5).child(1), context.styles.text.muted, branch);
        });
        let author = filter.author.as_deref().unwrap_or("Author");
        writer.container(node.child(6), styles.log_chip, |writer| {
            writer.text_styled(node.child(6).child(1), context.styles.text.muted, author);
        });
        let date = filter.date_from.as_deref().unwrap_or("Date");
        writer.container(node.child(7), styles.log_chip, |writer| {
            writer.text_styled(node.child(7).child(1), context.styles.text.muted, date);
        });
        let path = filter.path.as_deref().unwrap_or("Path");
        writer.container(node.child(8), styles.log_chip, |writer| {
            writer.text_styled(node.child(8).child(1), context.styles.text.muted, path);
        });
        spacer(writer, context, node.child(9));
        icon_button(
            writer,
            node.child(10),
            styles.diff_icon_btn,
            IconId::Refresh,
            context.styles.text.muted,
            g3_action(context, G3Command::GitLogRefresh),
        );
        icon_button(
            writer,
            node.child(11),
            styles.diff_icon_btn,
            IconId::Locate,
            context.styles.text.muted,
            g3_action(context, G3Command::GitLogLocateHead),
        );
    });
}

fn chip_toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    command: G3Command,
) {
    let styles = &context.styles.shell.git_diff;
    let style = if active {
        styles.log_chip_active
    } else {
        styles.log_chip
    };
    let fg = if active {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.begin_container(node, style);
    writer.on_click(g3_action(context, command));
    writer.text_styled(node.child(1), fg, label);
    writer.end();
}

fn emit_commit_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    commit: &GitLogCommit,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let selected = context.view.git_log.selected_handle == Some(commit.handle);
    let row_style = if selected {
        styles.log_row_selected
    } else {
        styles.log_row
    };
    writer.begin_container(node, row_style);
    writer.on_click(
        context
            .routes
            .git_log_select_commit
            .bind(commit.handle.raw()),
    );
    let dot_style = styles.log_lane_colors[commit.color_slot % styles.log_lane_colors.len()];
    let lanes = context.view.git_log.max_lanes.clamp(1, 5);
    writer.container(
        node.child(1),
        context.styles.shell.frame.fit_row,
        |writer| {
            for lane in 0..lanes {
                let marker = node.child(1).child(lane as u64 + 1);
                if lane == commit.lane {
                    writer.begin_container(marker, dot_style);
                    writer.end();
                } else {
                    let glyph = if commit.incoming_lanes.contains(&lane)
                        || commit.outgoing_lanes.contains(&lane)
                    {
                        "│"
                    } else {
                        " "
                    };
                    writer.text_static(marker, context.styles.text.dim, glyph);
                }
            }
        },
    );
    if let Some(first_ref) = commit.refs.first() {
        let short_ref = truncate_chars(first_ref, 16);
        writer.container(node.child(2), styles.log_chip_active, |writer| {
            writer.text_styled(
                node.child(2).child(1),
                context.styles.text.accent,
                &short_ref,
            );
        });
    }
    let short_subject = truncate_chars(&commit.subject, 46);
    let short_author = truncate_chars(&commit.author, 12);
    writer.text_styled(node.child(3), context.styles.text.body, &short_subject);
    spacer(writer, context, node.child(4));
    writer.text_styled(node.child(5), context.styles.text.dim, &short_author);
    writer.text_styled(node.child(6), context.styles.text.dim, &commit.date);
    writer.end();
}

/// Truncates text cleanly by Unicode scalar values and appends `…` when clipped.
fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}
