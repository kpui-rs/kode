// @author kongweiguang

//! Center Git Log pane: localized filter bar, paginated commit rows, and lane-colored dots.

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
                "打开 Git 仓库以查看提交历史",
            );
            return;
        }
        if data.commits.is_empty() {
            writer.text_static(
                node.child(4),
                context.styles.text.dim,
                "没有匹配当前筛选条件的提交",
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

/// Emits compact localized pagination without duplicating a Next button beside the Load More button.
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
            writer.text_static(prev.child(1), context.styles.text.accent, "上一页");
            writer.end();
        }
        if data.has_more {
            let more = node.child(3);
            writer.begin_container(more, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogLoadMore));
            writer.text_static(more.child(1), context.styles.text.accent, "加载更多提交…");
            writer.end();
        } else if end < data.commits.len() {
            let next = node.child(2);
            writer.begin_container(next, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogGraphPageDown));
            writer.text_static(next.child(1), context.styles.text.accent, "下一页");
            writer.end();
        }
        spacer(writer, context, node.child(4));
        let count_text = if data.commits.is_empty() {
            "0".to_owned()
        } else {
            format!("{}-{}/{}", start + 1, end, data.commits.len())
        };
        writer.text_styled(node.child(5), context.styles.text.dim, &count_text);
    });
}

fn emit_filter_bar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let filter = &context.view.git_log.filter;
    writer.container(node, styles.log_filter_bar, |writer| {
        let query_node = node.child(2);
        writer.begin_container(query_node, styles.log_chip);
        writer.on_click(super::super::super::common::command_action(
            context,
            crate::workbench_app::messages::Command::FocusGitLogFilter,
        ));
        writer.icon(
            query_node.child(1),
            IconId::Search,
            context.styles.text.muted,
        );
        let live_query = if !context.shell.w6.git_log_query.is_empty() {
            context.shell.w6.git_log_query.as_str()
        } else {
            filter.query.as_str()
        };
        let clipped: String = live_query.chars().take(120).collect();
        let (query_label, query_style) = if live_query.trim().is_empty() {
            ("搜索提交或哈希…", context.styles.text.dim)
        } else {
            (clipped.as_str(), context.styles.text.body)
        };
        writer.text_styled(query_node.child(2), query_style, query_label);
        writer.end();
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
        let branch = filter.branch.as_deref().unwrap_or("全部");
        writer.container(node.child(5), styles.log_chip, |writer| {
            writer.text_styled(node.child(5).child(1), context.styles.text.muted, branch);
        });
        let author = filter.author.as_deref().unwrap_or("作者");
        writer.container(node.child(6), styles.log_chip, |writer| {
            writer.text_styled(node.child(6).child(1), context.styles.text.muted, author);
        });
        let date = filter.date_from.as_deref().unwrap_or("日期");
        writer.container(node.child(7), styles.log_chip, |writer| {
            writer.text_styled(node.child(7).child(1), context.styles.text.muted, date);
        });
        let path = filter.path.as_deref().unwrap_or("路径");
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
    let ref_budget = commit.refs.first().map_or(0.0, |first_ref| {
        let short = truncate_width(first_ref, 14);
        let cols = display_width(&short) as f32;
        writer.container(node.child(2), styles.log_chip_active, |writer| {
            writer.text_styled(node.child(2).child(1), context.styles.text.accent, &short);
        });
        cols * 7.0 + 18.0
    });
    let subject_cols = commit_subject_budget_cols(context, lanes, ref_budget);
    let short_subject = truncate_width(&commit.subject, subject_cols);
    let short_author = truncate_width(&commit.author, 10);
    let short_date = compact_date(&commit.date);
    writer.text_styled(node.child(3), context.styles.text.body, &short_subject);
    spacer(writer, context, node.child(4));
    writer.text_styled(node.child(5), context.styles.text.dim, &short_author);
    writer.text_styled(node.child(6), context.styles.text.dim, &short_date);
    writer.end();
}

/// Computes responsive display-column budget for the commit subject so author and date never overlap.
fn commit_subject_budget_cols(context: &RenderContext<'_>, lanes: usize, ref_px: f32) -> usize {
    let rail_and_refs = if context.shell.git_tree_collapsed {
        28.0 + 1.0
    } else {
        28.0 + 164.0 + 2.0
    };
    let center_w =
        (context.viewport.width.0 - 76.0 - 18.0 - rail_and_refs - 300.0 - 1.0).max(240.0);
    let reserved = lanes as f32 * 12.0 + ref_px + 76.0 + 76.0 + 40.0;
    let usable = (center_w - reserved).max(110.0);
    (usable / 7.2).floor().clamp(16.0, 46.0) as usize
}

/// Returns the display column width (`1` for ASCII, `2` for wide Unicode scalars).
pub(super) fn display_width(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

/// Keeps the compact date token (`YYYY-MM-DD`) so long timestamps never crowd the subject column.
fn compact_date(raw: &str) -> String {
    let token = raw.split_whitespace().next().unwrap_or(raw);
    truncate_width(token, 10)
}

/// Truncates text by display column width (`1` ASCII, `2` CJK/wide) and appends `…` when clipped.
pub(super) fn truncate_width(text: &str, max_cols: usize) -> String {
    if max_cols == 0 || display_width(text) <= max_cols {
        return text.to_owned();
    }
    let limit = max_cols.saturating_sub(1);
    let mut used = 0_usize;
    let mut out = String::new();
    for ch in text.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > limit {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}
