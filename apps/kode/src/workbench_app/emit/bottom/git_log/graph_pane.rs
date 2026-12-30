// @author kongweiguang

//! Center Git Log pane: single `28px` filter bar, ultra-dense `22px` commit rows with leftmost
//! `3px` colored repo stripe, graph lanes, subject, inline ref pills, author, and `YYYY-MM-DD HH:mm`.

mod badges;
mod empty;
mod filter_bar;

use kode_git::{GitLogCommit, GraphRowLayout, MAX_VISIBLE_LANES, merge_commit_refs};
use kpui::prelude::{NodeKey, SlotWriter};

pub(super) use self::badges::emit_winc_ref_badges;
use self::badges::{emit_overflow_ref_popover, estimate_badges_width};
use self::filter_bar::emit_filter_bar;
use super::super::super::common::{RenderContext, g3_action, spacer};
use super::canvas_graph::{
    LANE_WIDTH_PX, RowGraphStyle, RowNodeStyle, UncommittedNodeStyle, emit_row_graph_canvas,
    emit_uncommitted_graph_canvas,
};
use super::graph_lanes_ui::{emit_lane_cell, lane_cells_for_row, truncate_width};
use super::log_models::{VIRTUAL_UNCOMMITTED_HANDLE, VirtualUncommittedRow};
use super::popups::{GitLogW9Routes, emit_repo_op_banner};
use super::repo_visuals::emit_repo_stripe;
use super::winc_icons::{apply_fixed_h, apply_fixed_w};
use super::winc_palette::{
    VIVID_SELECT_BG, collect_workspace_repo_names, format_full_timestamp,
    repo_badge_color_in_workspace,
};
use super::{
    GIT_LOG_COMMIT_ROW_HEIGHT_PX, LOG_BRANCHES_WIDTH_PX, LOG_HEADER_HEIGHT_PX, LOG_RAIL_WIDTH_PX,
    winc_palette,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::G3Command;

const BADGE_SHARE: f32 = 0.45;
const AUTHOR_COL_WIDTH_PX: f32 = 104.0;
const DATE_COL_WIDTH_PX: f32 = 118.0;

fn visible_commit_budget(context: &RenderContext<'_>) -> usize {
    if let Some(height) = context
        .view
        .pane_heights
        .git_log_px
        .filter(|height| height.is_finite() && *height > 0.0)
    {
        let usable = (height - LOG_HEADER_HEIGHT_PX).max(GIT_LOG_COMMIT_ROW_HEIGHT_PX);
        return (usable / GIT_LOG_COMMIT_ROW_HEIGHT_PX).floor().max(1.0) as usize;
    }
    let legacy_rows = context.view.pane_heights.git_log_visible_rows(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
    );
    ((legacy_rows as f32 * 28.0 / GIT_LOG_COMMIT_ROW_HEIGHT_PX)
        .floor()
        .max(1.0)) as usize
}

fn estimate_list_width(context: &RenderContext<'_>, combined_empty: bool) -> f32 {
    let panes = crate::workbench_app::layout_prefs::GitPaneVisibility {
        refs_visible: !context.shell.git_tree_collapsed,
        details_visible: !combined_empty && !context.shell.git_details_collapsed,
    };
    let (refs_w, details_w) = if let Some(w10) = context.w10 {
        let r = if panes.refs_visible {
            w10.layout_prefs
                .effective_git_refs_width(context.viewport.width.0, panes)
        } else {
            0.0
        };
        let d = if panes.details_visible {
            w10.layout_prefs
                .effective_git_details_width(context.viewport.width.0, panes)
        } else {
            0.0
        };
        (r, d)
    } else {
        (
            if panes.refs_visible { LOG_BRANCHES_WIDTH_PX } else { 0.0 },
            if panes.details_visible { 340.0 } else { 0.0 },
        )
    };
    let rail_and_refs = LOG_RAIL_WIDTH_PX + refs_w + if panes.refs_visible { 2.0 } else { 1.0 };
    (context.viewport.width.0 - 80.0 - rail_and_refs - details_w - 1.0).max(260.0)
}

/// Emits the combined centered empty state spanning the list + details area.
pub(super) fn emit_combined_empty(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let list_w = estimate_list_width(context, true);
    empty::emit_combined_empty(writer, context, node, routes, list_w);
}

/// Emits the center commit graph pane with single `28px` filter bar and `22px` commit rows.
pub(super) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let list_w = estimate_list_width(context, false);
    let start = data
        .graph_scroll_offset
        .min(data.commits.len().saturating_sub(1));
    writer.container(node, styles.log_center_pane, |writer| {
        if context.shell.git_filter_bar_open {
            emit_filter_bar(writer, context, node.child(1), routes, list_w);
            writer.begin_container(node.child(2), styles.diff_divider_h);
            writer.end();
        }
        if let Some(banner) = data.repo_op_banner.as_ref() {
            emit_repo_op_banner(writer, context, node.child(9), banner, routes);
        }
        let visible_budget = visible_commit_budget(context);
        let show_virtual = start == 0 && data.virtual_uncommitted.is_some();
        emit_commit_rows(
            writer,
            context,
            CommitRowsParams {
                start,
                visible_budget,
                show_virtual,
                list_w,
            },
            node.child(20),
            routes,
        );
        let end = (start + visible_budget).min(data.commits.len());
        if (data.loading_more && end >= data.commits.len()) || data.load_more_failed {
            emit_prefetch_status(writer, context, node.child(21));
        }
        if let Some((_, overflow_refs)) = data.overflow_ref_popover.as_ref() {
            emit_overflow_ref_popover(writer, context, overflow_refs, node.child(22));
        }
    });
}

struct CommitRowsParams {
    start: usize,
    visible_budget: usize,
    show_virtual: bool,
    list_w: f32,
}

fn emit_commit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    params: CommitRowsParams,
    rows: NodeKey,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let max_lanes = data
        .graph_rows
        .iter()
        .map(|r| r.active_lanes as usize)
        .fold(data.max_lanes, usize::max)
        .clamp(1, MAX_VISIBLE_LANES);
    let selected_lane = data
        .selected_handle
        .filter(|_| !data.virtual_row_selected)
        .and_then(|h| data.commits.iter().position(|c| c.handle == h))
        .and_then(|idx| data.graph_rows.get(idx))
        .map(|g| g.node_lane);
    let head_info = find_head_lane(data);
    let workspace_names = collect_workspace_repo_names(context);
    let fallback_repo = active_repo_name(context);
    let default_stripe = repo_badge_color_in_workspace(fallback_repo, &workspace_names);
    writer.container(rows, styles.log_center_pane, |writer| {
        if let Some(uncommitted) = data.virtual_uncommitted.as_ref()
            && params.show_virtual
        {
            emit_virtual_uncommitted_row(
                writer,
                context,
                uncommitted,
                max_lanes,
                head_info,
                default_stripe,
                rows.child(50),
            );
        }
        let take_commits = if params.show_virtual {
            params.visible_budget.saturating_sub(1)
        } else {
            params.visible_budget
        };
        for (offset, commit) in data
            .commits
            .iter()
            .skip(params.start)
            .take(take_commits)
            .enumerate()
        {
            let layout = data.graph_rows.get(params.start + offset);
            let owner_name = data
                .commit_repo_names
                .get(&commit.handle)
                .map_or(fallback_repo, String::as_str);
            let stripe_color = repo_badge_color_in_workspace(owner_name, &workspace_names);
            emit_commit_row(
                writer,
                context,
                commit,
                layout,
                RowRenderParams {
                    lanes: max_lanes,
                    list_w: params.list_w,
                    highlight_lane: selected_lane,
                    stripe_color,
                },
                rows.child(100 + commit.handle.raw()),
                routes,
            );
        }
    });
}

fn active_repo_name<'a>(context: &'a RenderContext<'_>) -> &'a str {
    let multi = &context.shell.w6.git_multi;
    if let Some(idx) = multi.log_filter_repo_index.or(multi.active_index)
        && let Some(repo) = multi.repos.get(idx)
    {
        return repo.name.as_str();
    }
    if !context.view.git_log.repo_name.is_empty() {
        return context.view.git_log.repo_name.as_str();
    }
    "kode"
}

fn find_head_lane(data: &crate::workbench_app::controller::GitLogViewData) -> (usize, u8, bool) {
    let head_idx = data.commits.iter().position(|c| {
        data.head_branch.as_deref().is_some_and(|head| {
            c.refs
                .iter()
                .any(|r| r.contains(&format!("HEAD -> {head}")) || r == "HEAD")
        })
    });
    match head_idx.and_then(|idx| data.graph_rows.get(idx).map(|g| (idx, g))) {
        Some((idx, g)) => (usize::from(g.node_lane), g.color_index, idx == 0),
        None => (0, 0, !data.commits.is_empty()),
    }
}

#[derive(Clone, Copy)]
struct RowRenderParams {
    lanes: usize,
    list_w: f32,
    highlight_lane: Option<u8>,
    stripe_color: kpui::types::Color,
}

fn emit_virtual_uncommitted_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &VirtualUncommittedRow,
    lanes: usize,
    (head_lane, head_color, head_first): (usize, u8, bool),
    stripe_color: kpui::types::Color,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let selected = context.view.git_log.virtual_row_selected;
    let row_bg = if selected { VIVID_SELECT_BG } else { palette.bg };
    writer.begin_container(node, if selected { styles.log_row_selected } else { styles.log_row });
    apply_fixed_h(writer, GIT_LOG_COMMIT_ROW_HEIGHT_PX);
    writer.on_click(
        context
            .routes
            .git_log_select_commit
            .bind(VIRTUAL_UNCOMMITTED_HANDLE.raw()),
    );
    emit_repo_stripe(
        writer,
        node.child(90),
        context.styles.shell.frame.fit_row,
        GIT_LOG_COMMIT_ROW_HEIGHT_PX,
        stripe_color,
    );
    emit_uncommitted_graph_canvas(
        writer,
        node.child(1),
        context.styles.shell.frame.fit_row,
        UncommittedNodeStyle {
            lanes,
            head_lane,
            head_color_index: head_color,
            connect_down: head_first,
            is_dark: palette.is_dark,
            row_bg,
        },
    );
    let summary_label = row.summary_label();
    writer.text_styled(
        node.child(2),
        if selected { context.styles.text.white } else { context.styles.text.muted },
        &summary_label,
    );
    let count_text = if row.conflict_count > 0 {
        tr_args(
            "git-log-uncommitted-count-conflicts",
            &[
                ("count", kode_core::i18n::ArgValue::Int(row.total_files as i64)),
                ("conflicts", kode_core::i18n::ArgValue::Int(row.conflict_count as i64)),
            ],
        )
    } else {
        tr_args(
            "git-log-uncommitted-count",
            &[("count", kode_core::i18n::ArgValue::Int(row.total_files as i64))],
        )
    };
    writer.text_styled(node.child(3), context.styles.text.dim, &count_text);
    spacer(writer, context, node.child(4));
    writer.end();
}

fn emit_commit_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    commit: &GitLogCommit,
    graph_layout: Option<&GraphRowLayout>,
    params: RowRenderParams,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let selected = !context.view.git_log.virtual_row_selected
        && context.view.git_log.selected_handle == Some(commit.handle);
    writer.begin_container(node, if selected { styles.log_row_selected } else { styles.log_row });
    apply_fixed_h(writer, GIT_LOG_COMMIT_ROW_HEIGHT_PX);
    writer.on_click(
        context
            .routes
            .git_log_select_commit
            .bind(commit.handle.raw()),
    );
    if let Some(menu_route) = routes.open_commit_menu {
        writer.on_secondary_click(menu_route.bind(commit.handle.raw()));
    }
    // Leftmost 3px vertical repository color stripe (`height: 22px`).
    emit_repo_stripe(
        writer,
        node.child(90),
        context.styles.shell.frame.fit_row,
        GIT_LOG_COMMIT_ROW_HEIGHT_PX,
        params.stripe_color,
    );
    let ref_summary = merge_commit_refs(&commit.refs, context.view.git_log.head_branch.as_deref());
    let row_bg = if selected { VIVID_SELECT_BG } else { palette.bg };
    let is_head = ref_summary.visible.iter().any(|badge| badge.is_head);
    if let Some(layout) = graph_layout {
        emit_row_graph_canvas(
            writer,
            node.child(1),
            context.styles.shell.frame.fit_row,
            layout,
            params.lanes,
            RowGraphStyle {
                is_merge_commit: commit.parents.len() > 1,
                is_dark: palette.is_dark,
            },
            RowNodeStyle {
                is_head,
                background: row_bg,
                highlight_lane: params.highlight_lane,
            },
        );
    } else {
        emit_row_lane_fallback(writer, context, commit, graph_layout, params.lanes, node.child(1));
    }

    let is_merge = commit.parents.len() > 1;
    let subject_style = if selected {
        context.styles.text.white
    } else if !is_merge {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    let graph_w = (params.lanes.clamp(1, MAX_VISIBLE_LANES) as f32) * LANE_WIDTH_PX;
    let avail_subject_px =
        (params.list_w - graph_w - AUTHOR_COL_WIDTH_PX - DATE_COL_WIDTH_PX - 36.0).max(90.0);
    let badge_w = estimate_badges_width(&ref_summary.visible).min(avail_subject_px * BADGE_SHARE);
    let subject_cols = ((avail_subject_px - badge_w - 8.0).max(60.0) / 6.3).floor() as usize;
    let short_subject = truncate_width(&commit.subject, subject_cols.max(10));
    writer.text_styled(node.child(2), subject_style, &short_subject);
    spacer(writer, context, node.child(3));
    if !ref_summary.visible.is_empty() {
        emit_winc_ref_badges(writer, context, &ref_summary.visible, &palette, node.child(4));
    }
    emit_author_and_date_cells(writer, context, commit, selected, node);
    writer.end();
}

fn emit_author_and_date_cells(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    commit: &GitLogCommit,
    selected: bool,
    node: NodeKey,
) {
    let author_cell = node.child(5);
    writer.begin_container(author_cell, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, AUTHOR_COL_WIDTH_PX);
    let short_author = truncate_width(&commit.author, 14);
    let author_style = if selected {
        context.styles.text.white
    } else {
        context.styles.text.title
    };
    writer.text_styled(author_cell.child(1), author_style, &short_author);
    writer.end();

    let date_cell = node.child(6);
    writer.begin_container(date_cell, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, DATE_COL_WIDTH_PX);
    spacer(writer, context, date_cell.child(1));
    let date_text = format_full_timestamp(&commit.date);
    let date_style = if selected {
        context.styles.text.white
    } else {
        context.styles.text.muted
    };
    writer.text_styled(date_cell.child(2), date_style, &date_text);
    writer.end();
}

fn emit_prefetch_status(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.container(node, styles.diff_fold_bar, |writer| {
        if data.loading_more {
            writer.text_styled(node.child(3), context.styles.text.dim, &tr("git-log-loading-more"));
        }
        if data.load_more_failed {
            let retry = node.child(4);
            writer.begin_container(retry, styles.log_chip);
            writer.on_click(g3_action(context, G3Command::GitLogLoadMore));
            writer.text_styled(
                retry.child(1),
                context.styles.text.warn,
                &tr("git-log-load-more-failed"),
            );
            writer.end();
        }
    });
}

fn emit_row_lane_fallback(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    commit: &GitLogCommit,
    graph_layout: Option<&GraphRowLayout>,
    lanes: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let fallback_cells = graph_layout.map(|layout| lane_cells_for_row(layout, lanes));
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        for lane in 0..lanes {
            let marker = node.child(lane as u64 + 1);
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
    });
}
