// @author kongweiguang

//! Center Git Log pane: aligned `36px` filter bar, hollow uncommitted Row 0, Winc graph,
//! right-aligned soft-tinted ref badges (max 50%), djb2 author avatars, and right-aligned dates.

mod badges;
mod empty;
mod filter_bar;

use std::time::{SystemTime, UNIX_EPOCH};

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
use super::winc_icons::{apply_fixed_h, apply_fixed_w, emit_author_avatar};
use super::winc_palette::format_list_time;
use super::{
    GIT_LOG_COMMIT_ROW_HEIGHT_PX, LOG_BRANCHES_WIDTH_PX, LOG_HEADER_HEIGHT_PX, LOG_RAIL_WIDTH_PX,
    winc_palette,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::G3Command;

/// Maximum share of the subject column reserved for inline right-aligned ref badges.
const BADGE_SHARE: f32 = 0.50;
/// Top inset above the first commit row matching Winc `LOG_LIST_PAD`.
const LOG_LIST_TOP_PAD_PX: f32 = 8.0;
/// Minimum list width before author names smoothly collapse to avatar-only mode.
const AUTHOR_MIN_LIST_PX: f32 = 620.0;

/// Computes visible graph rows from the committed Git Log height and synchronized `24px` pitch.
fn visible_commit_budget(context: &RenderContext<'_>) -> usize {
    if let Some(height) = context
        .view
        .pane_heights
        .git_log_px
        .filter(|height| height.is_finite() && *height > 0.0)
    {
        let usable = (height - LOG_HEADER_HEIGHT_PX - LOG_LIST_TOP_PAD_PX)
            .max(GIT_LOG_COMMIT_ROW_HEIGHT_PX);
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

/// Estimates the rendered center list width for responsive header/column budgeting.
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
        (if panes.refs_visible { LOG_BRANCHES_WIDTH_PX } else { 0.0 }, if panes.details_visible { 340.0 } else { 0.0 })
    };
    let rail_and_refs = LOG_RAIL_WIDTH_PX + refs_w + if panes.refs_visible { 2.0 } else { 1.0 };
    (context.viewport.width.0 - 80.0 - rail_and_refs - details_w - 1.0).max(260.0)
}

/// Emits the combined centered empty state spanning the list + details area (`git-empty.dark.png`).
pub(super) fn emit_combined_empty(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let list_w = estimate_list_width(context, true);
    empty::emit_combined_empty(writer, context, node, routes, list_w);
}

/// Emits the center commit graph pane with Winc `36px` filter bar, Row 0, and `12px` lane graph.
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
        let pad_top = node.child(10);
        writer.begin_container(pad_top, context.styles.shell.frame.fit_row);
        apply_fixed_h(writer, LOG_LIST_TOP_PAD_PX);
        writer.end();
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
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let selected_lane = data
        .selected_handle
        .filter(|_| !data.virtual_row_selected)
        .and_then(|h| data.commits.iter().position(|c| c.handle == h))
        .and_then(|idx| data.graph_rows.get(idx))
        .map(|g| g.node_lane);
    let head_info = find_head_lane(data);
    let show_author_name = params.list_w >= AUTHOR_MIN_LIST_PX - 120.0;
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
            emit_commit_row(
                writer,
                context,
                commit,
                layout,
                RowRenderParams {
                    lanes: max_lanes,
                    list_w: params.list_w,
                    now_secs,
                    highlight_lane: selected_lane,
                    show_author_name,
                },
                rows.child(100 + commit.handle.raw()),
                routes,
            );
        }
    });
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
    now_secs: i64,
    highlight_lane: Option<u8>,
    show_author_name: bool,
}

/// Emits Winc's clean hollow-circle `Uncommitted changes` Row 0 (NO blue square badge box!).
fn emit_virtual_uncommitted_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &VirtualUncommittedRow,
    lanes: usize,
    (head_lane, head_color, head_first): (usize, u8, bool),
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let selected = context.view.git_log.virtual_row_selected;
    let row_bg = if selected { palette.selected_bg } else { palette.bg };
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
            .bind(VIRTUAL_UNCOMMITTED_HANDLE.raw()),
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
    let label_style = if selected {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.text_styled(node.child(2), label_style, &summary_label);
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

/// Emits one Winc commit row with readable selection contrast, right-aligned soft ref badges,
/// djb2 author avatar + name, and right-aligned monospace date.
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
    let ref_summary = merge_commit_refs(&commit.refs, context.view.git_log.head_branch.as_deref());
    let row_bg = if selected { palette.selected_bg } else { palette.bg };
    let is_head = ref_summary.visible.iter().any(|badge| badge.is_head);
    if let Some(layout) = graph_layout {
        emit_row_graph_canvas(writer, node.child(1), context.styles.shell.frame.fit_row, layout, params.lanes,
            RowGraphStyle { is_merge_commit: commit.parents.len() > 1, is_dark: palette.is_dark },
            RowNodeStyle { is_head, background: row_bg, highlight_lane: params.highlight_lane },
        );
    } else {
        emit_row_lane_fallback(
            writer,
            context,
            commit,
            graph_layout,
            params.lanes,
            node.child(1),
        );
    }

    let is_merge = commit.parents.len() > 1;
    let subject_style = if selected || !is_merge {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    let graph_w = (params.lanes.clamp(1, MAX_VISIBLE_LANES) as f32) * LANE_WIDTH_PX;
    let author_w = if params.show_author_name { 112.0 } else { 22.0 };
    let date_w = 82.0;
    let avail_subject_px = (params.list_w - graph_w - author_w - date_w - 40.0).max(96.0);
    let badge_w = estimate_badges_width(&ref_summary.visible).min(avail_subject_px * BADGE_SHARE);
    let subject_cols = ((avail_subject_px - badge_w - 10.0).max(60.0) / 6.3).floor() as usize;
    let short_subject = truncate_width(&commit.subject, subject_cols.max(10));
    writer.text_styled(node.child(2), subject_style, &short_subject);
    spacer(writer, context, node.child(3));
    if !ref_summary.visible.is_empty() {
        emit_winc_ref_badges(writer, context, &ref_summary.visible, &palette, node.child(4));
    }
    emit_author_and_date_cells(writer, context, commit, &palette, (params, author_w, date_w, selected), node);
    writer.end();
}

fn emit_author_and_date_cells(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    commit: &GitLogCommit,
    palette: &winc_palette::WincLogPalette,
    (params, author_w, date_w, selected): (RowRenderParams, f32, f32, bool),
    node: NodeKey,
) {
    let author_cell = node.child(5);
    writer.begin_container(author_cell, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, author_w);
    emit_author_avatar(
        writer,
        author_cell.child(1),
        context.styles.shell.frame.fit_row,
        &commit.author,
        &commit.author_email,
        palette,
    );
    if params.show_author_name {
        let short_author = truncate_width(&commit.author, 13);
        let author_style = if selected {
            context.styles.text.body
        } else {
            context.styles.text.muted
        };
        writer.text_styled(author_cell.child(2), author_style, &short_author);
    }
    writer.end();

    let date_cell = node.child(6);
    writer.begin_container(date_cell, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, date_w);
    spacer(writer, context, date_cell.child(1));
    let date_text = format_list_time(&commit.date, params.now_secs);
    let date_style = if selected {
        context.styles.text.body
    } else {
        context.styles.text.dim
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
