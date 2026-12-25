// @author kongweiguang

//! Center Git Log pane: wide filter box, 4 dropdown chips, Virtual Row 0, and 8-lane graph.

use kode_git::{GitLogCommit, GraphRowLayout, MAX_VISIBLE_LANES};
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action, g3_action, icon_button, spacer};
use super::graph_lanes_ui::{
    compact_date, display_width, emit_lane_cell, lane_cells_for_row, truncate_width,
};
use super::popups::{GitLogW9Routes, emit_repo_op_banner};
use super::w9_types::{GitLogFilterDropdown, VIRTUAL_UNCOMMITTED_HANDLE, VirtualUncommittedRow};
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::messages::{Command, G3Command};

const MAX_VISIBLE_COMMITS: usize = GitLogController::MAX_VISIBLE_GRAPH_COMMITS;

/// Emits the center commit graph pane with wide filter bar, Virtual Row 0, and 8-lane graph.
pub(super) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let start = data
        .graph_scroll_offset
        .min(data.commits.len().saturating_sub(1));
    writer.container(node, styles.log_center_pane, |writer| {
        if context.shell.git_filter_bar_open {
            emit_filter_bar(writer, context, node.child(1), routes);
            writer.begin_container(node.child(2), styles.diff_divider_h);
            writer.end();
        }
        if let Some(banner) = data.repo_op_banner.as_ref() {
            emit_repo_op_banner(writer, context, node.child(9), banner, routes);
        }
        if !data.available {
            writer.text_static(
                node.child(3),
                context.styles.text.dim,
                "打开 Git 仓库以查看提交历史",
            );
            return;
        }
        let show_virtual = start == 0 && data.virtual_uncommitted.is_some();
        if data.commits.is_empty() && !show_virtual {
            writer.text_static(
                node.child(4),
                context.styles.text.dim,
                "没有匹配当前筛选条件的提交",
            );
        } else {
            let max_lanes = data
                .graph_rows
                .iter()
                .map(|r| r.active_lanes as usize)
                .fold(data.max_lanes, usize::max)
                .clamp(1, MAX_VISIBLE_LANES);
            let rows = node.child(20);
            writer.container(rows, styles.log_center_pane, |writer| {
                if let Some(uncommitted) = data.virtual_uncommitted.as_ref()
                    && show_virtual
                {
                    emit_virtual_uncommitted_row(
                        writer,
                        context,
                        uncommitted,
                        max_lanes,
                        rows.child(50),
                    );
                }
                let take_commits = if show_virtual {
                    MAX_VISIBLE_COMMITS.saturating_sub(1)
                } else {
                    MAX_VISIBLE_COMMITS
                };
                for (offset, commit) in data
                    .commits
                    .iter()
                    .skip(start)
                    .take(take_commits)
                    .enumerate()
                {
                    let layout = data.graph_rows.get(start + offset);
                    emit_commit_row(
                        writer,
                        context,
                        commit,
                        layout,
                        max_lanes,
                        rows.child(100 + commit.handle.raw()),
                        routes,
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

/// Emits Virtual Row 0 (uncommitted changes) pinned above commit history with a live file count badge.
fn emit_virtual_uncommitted_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &VirtualUncommittedRow,
    lanes: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let selected = context.view.git_log.virtual_row_selected;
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
            .bind(VIRTUAL_UNCOMMITTED_HANDLE.raw()),
    );
    writer.container(
        node.child(1),
        context.styles.shell.frame.fit_row,
        |writer| {
            for lane in 0..lanes {
                let marker = node.child(1).child(lane as u64 + 1);
                if lane == 0 {
                    let dot_style = if row.conflict_count > 0 {
                        styles.log_lane_colors[3]
                    } else {
                        styles.log_lane_colors[0]
                    };
                    writer.begin_container(marker, dot_style);
                    writer.end();
                } else {
                    writer.text_static(marker, context.styles.text.dim, " ");
                }
            }
        },
    );
    let badge = row.count_badge();
    writer.container(node.child(2), styles.log_chip_active, |writer| {
        let badge_fg = if row.conflict_count > 0 {
            context.styles.text.error
        } else {
            context.styles.text.accent
        };
        writer.text_styled(node.child(2).child(1), badge_fg, &badge);
    });
    writer.text_static(
        node.child(3),
        context.styles.text.title,
        row.summary_label(),
    );
    spacer(writer, context, node.child(4));
    let meta = if row.conflict_count > 0 {
        format!("冲突 {}", row.conflict_count)
    } else {
        format!(
            "+{} ~{} ?{}",
            row.staged_count, row.unstaged_count, row.untracked_count
        )
    };
    writer.text_styled(node.child(5), context.styles.text.dim, &meta);
    writer.end();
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

fn emit_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let filter = &data.filter;
    writer.container(node, styles.log_filter_bar, |writer| {
        // Use `dock.input` (`grow()` width, text cursor, hover/focus border) so the search box stays wide.
        let query_node = node.child(2);
        writer.begin_container(query_node, context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::FocusGitLogFilter));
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
            ("搜索提交、作者或哈希…", context.styles.text.dim)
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
        emit_filter_dropdown_chips(writer, context, node, routes);
        if data.active_filter_count > 0 {
            icon_button(
                writer,
                node.child(9),
                styles.diff_icon_btn,
                IconId::Trash,
                context.styles.text.accent,
                g3_action(context, G3Command::GitLogClearFilters),
            );
        }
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

fn emit_filter_dropdown_chips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let data = &context.view.git_log;
    let filter = &data.filter;
    dropdown_chip(
        writer,
        context,
        node.child(5),
        filter.branch.as_deref().unwrap_or("分支"),
        filter.branch.is_some() || data.active_dropdown == GitLogFilterDropdown::Branch,
        GitLogFilterDropdown::Branch,
        routes,
    );
    dropdown_chip(
        writer,
        context,
        node.child(6),
        filter.author.as_deref().unwrap_or("作者"),
        filter.author.is_some() || data.active_dropdown == GitLogFilterDropdown::Author,
        GitLogFilterDropdown::Author,
        routes,
    );
    dropdown_chip(
        writer,
        context,
        node.child(7),
        filter.date_from.as_deref().unwrap_or("日期"),
        filter.date_from.is_some() || data.active_dropdown == GitLogFilterDropdown::Date,
        GitLogFilterDropdown::Date,
        routes,
    );
    dropdown_chip(
        writer,
        context,
        node.child(8),
        filter.path.as_deref().unwrap_or("路径"),
        filter.path.is_some() || data.active_dropdown == GitLogFilterDropdown::Path,
        GitLogFilterDropdown::Path,
        routes,
    );
}

fn dropdown_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    dropdown: GitLogFilterDropdown,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let short = format!("{} ▾", truncate_width(label, 10));
    writer.begin_container(
        node,
        if active {
            styles.log_chip_active
        } else {
            styles.log_chip
        },
    );
    if let Some(route) = routes.toggle_dropdown {
        writer.on_click(route.bind(dropdown.raw()));
    }
    let fg = if active {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.text_styled(node.child(1), fg, &short);
    writer.end();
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
    graph_layout: Option<&GraphRowLayout>,
    lanes: usize,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let selected = !context.view.git_log.virtual_row_selected
        && context.view.git_log.selected_handle == Some(commit.handle);
    writer.begin_container(
        node,
        if selected {
            styles.log_row_selected
        } else {
            styles.log_row
        },
    );
    writer.on_click(
        context
            .routes
            .git_log_select_commit
            .bind(commit.handle.raw()),
    );
    if let Some(menu_route) = routes.open_commit_menu {
        writer.on_secondary_click(menu_route.bind(commit.handle.raw()));
    }
    let fallback_cells = graph_layout.map(|layout| lane_cells_for_row(layout, lanes));
    writer.container(
        node.child(1),
        context.styles.shell.frame.fit_row,
        |writer| {
            for lane in 0..lanes {
                let marker = node.child(1).child(lane as u64 + 1);
                if let Some(cells) = fallback_cells.as_ref()
                    && let Some(cell) = cells.get(lane).copied()
                {
                    emit_lane_cell(writer, context, marker, cell);
                } else if lane == commit.lane {
                    let dot_style =
                        styles.log_lane_colors[commit.color_slot % styles.log_lane_colors.len()];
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
