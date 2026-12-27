// @author kongweiguang

//! Center Git Log pane: wide filter box, 4 dropdown chips, Virtual Row 0, and 10-lane graph.

mod filter_bar;

use kode_core::i18n::ArgValue;
use kode_git::{GitLogCommit, GraphRowLayout, MAX_VISIBLE_LANES, RefBadgeKind, merge_commit_refs};
use kpui::prelude::{NodeKey, SlotWriter};

use self::filter_bar::emit_filter_bar;
use super::super::super::common::{RenderContext, g3_action, spacer};
use super::GIT_LOG_COMMIT_ROW_HEIGHT_PX;
use super::canvas_graph::{RowGraphStyle, RowNodeStyle, emit_row_graph_canvas};
use super::graph_lanes_ui::{
    compact_date, display_width, emit_lane_cell, lane_cells_for_row, truncate_width,
};
use super::log_models::{VIRTUAL_UNCOMMITTED_HANDLE, VirtualUncommittedRow};
use super::popups::{GitLogW9Routes, emit_repo_op_banner};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::G3Command;

/// Computes visible graph rows from the committed Git Log height and synchronized 22px pitch.
fn visible_commit_budget(context: &RenderContext<'_>) -> usize {
    if let Some(height) = context
        .view
        .pane_heights
        .git_log_px
        .filter(|height| height.is_finite() && *height > 0.0)
    {
        let usable = (height - 72.0).max(GIT_LOG_COMMIT_ROW_HEIGHT_PX);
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

/// Emits the center commit graph pane with wide filter bar, Virtual Row 0, and 10-lane graph.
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
        if data.loading {
            let msg = tr("git-log-loading");
            writer.text_styled(node.child(3), context.styles.text.dim, &msg);
            return;
        }
        if !data.available {
            let msg = tr("git-log-open-repo");
            writer.text_styled(node.child(3), context.styles.text.dim, &msg);
            return;
        }
        let visible_budget = visible_commit_budget(context);
        let show_virtual = start == 0 && data.virtual_uncommitted.is_some();
        if data.commits.is_empty() && !show_virtual {
            let msg = tr("git-log-no-matches");
            writer.text_styled(node.child(4), context.styles.text.dim, &msg);
        } else {
            emit_commit_rows(
                writer,
                context,
                start,
                visible_budget,
                show_virtual,
                node.child(20),
                routes,
            );
        }
        let end = (start + visible_budget).min(data.commits.len());
        if start > 0 || end < data.commits.len() || data.has_more {
            emit_pagination_footer(writer, context, start, end, node.child(21));
        }
        if let Some((_, overflow_refs)) = data.overflow_ref_popover.as_ref() {
            emit_overflow_ref_popover(writer, context, overflow_refs, node.child(22));
        }
    });
}

/// Emits Virtual Row 0 plus the visible slice of commit rows inside the center pane.
fn emit_commit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    start: usize,
    visible_budget: usize,
    show_virtual: bool,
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
    writer.container(rows, styles.log_center_pane, |writer| {
        if let Some(uncommitted) = data.virtual_uncommitted.as_ref()
            && show_virtual
        {
            emit_virtual_uncommitted_row(writer, context, uncommitted, max_lanes, rows.child(50));
        }
        let take_commits = if show_virtual {
            visible_budget.saturating_sub(1)
        } else {
            visible_budget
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

/// Emits the scrollable `+N` merged-ref overflow popover list (`260..440px` wide).
fn emit_overflow_ref_popover(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    refs: &[String],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_options_bar, |writer| {
        let heading = tr_args(
            "git-log-all-refs",
            &[("count", ArgValue::Int(refs.len() as i64))],
        );
        writer.text_styled(node.child(1), context.styles.text.dim, &heading);
        for (idx, r) in refs.iter().enumerate() {
            writer.text_styled(node.child(10 + idx as u64), context.styles.text.body, r);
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
    let summary_label = row.summary_label();
    writer.text_styled(node.child(3), context.styles.text.title, &summary_label);
    spacer(writer, context, node.child(4));
    let meta = if row.conflict_count > 0 {
        tr_args(
            "git-log-conflict-badge",
            &[("count", ArgValue::Int(row.conflict_count as i64))],
        )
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
            let prev_label = tr("git-log-prev-page");
            writer.text_styled(prev.child(1), context.styles.text.accent, &prev_label);
            writer.end();
        }
        let at_end = end >= data.commits.len();
        if end < data.commits.len() {
            let next = node.child(2);
            writer.begin_container(next, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogGraphPageDown));
            let next_label = tr("git-log-next-page");
            writer.text_styled(next.child(1), context.styles.text.accent, &next_label);
            writer.end();
        }
        if data.loading_more && at_end {
            let loading = tr("git-log-loading-more");
            writer.text_styled(node.child(3), context.styles.text.dim, &loading);
        }
        if data.load_more_failed {
            let retry = node.child(4);
            writer.begin_container(retry, styles.log_chip);
            writer.on_click(g3_action(context, G3Command::GitLogLoadMore));
            let retry_label = tr("git-log-load-more-failed");
            writer.text_styled(retry.child(1), context.styles.text.warn, &retry_label);
            writer.end();
        }
        spacer(writer, context, node.child(5));
        let count_text = if data.commits.is_empty() {
            "0".to_owned()
        } else {
            format!("{}-{}/{}", start + 1, end, data.commits.len())
        };
        writer.text_styled(node.child(6), context.styles.text.dim, &count_text);
    });
}

/// Emits a synchronized commit row with compact refs and dimmed merge subjects.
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
    let is_dark = matches!(
        context.shell.theme,
        crate::workbench_app::theme::UiTheme::Dark
    );
    let ref_summary = merge_commit_refs(&commit.refs, context.view.git_log.head_branch.as_deref());
    let card_bg = if selected {
        context.shell.theme.colors().active_row
    } else {
        context.shell.theme.colors().card
    };
    let is_head = ref_summary.visible.iter().any(|badge| badge.is_head);
    if let Some(layout) = graph_layout {
        let opts = RowGraphStyle {
            is_merge_commit: commit.parents.len() > 1,
            is_dark,
        };
        emit_row_graph_canvas(
            writer,
            node.child(1),
            context.styles.shell.frame.fit_row,
            layout,
            lanes,
            opts,
            RowNodeStyle {
                is_head,
                background: card_bg,
            },
        );
    } else {
        emit_row_lane_fallback(writer, context, commit, graph_layout, lanes, node.child(1));
    }
    let ref_budget = emit_ref_pills(writer, context, &ref_summary.visible, node.child(2));
    let subject_cols = commit_subject_budget_cols(context, lanes, ref_budget);
    let short_subject = truncate_width(&commit.subject, subject_cols);
    let short_author = truncate_width(&commit.author, 10);
    let short_date = compact_date(&commit.date);
    let subject_style = if commit.parents.len() > 1 {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.text_styled(node.child(3), subject_style, &short_subject);
    spacer(writer, context, node.child(4));
    writer.text_styled(node.child(5), context.styles.text.dim, &short_author);
    writer.text_styled(node.child(6), context.styles.text.dim, &short_date);
    writer.end();
}

/// Emits compact typed ref pills and returns their reserved subject-column width.
fn emit_ref_pills(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    badges: &[kode_git::MergedRefBadge],
    node: NodeKey,
) -> f32 {
    let styles = &context.styles.shell.git_diff;
    let mut width_px = 0.0_f32;
    for (index, badge) in badges.iter().enumerate() {
        let label = truncate_width(&badge.label, 16);
        let pill_width = display_width(&label) as f32;
        let style = match badge.kind {
            RefBadgeKind::HeadBranch => styles.log_ref_pill_head,
            RefBadgeKind::LocalRemotePair | RefBadgeKind::Local => styles.log_ref_pill_local,
            RefBadgeKind::Remote => styles.log_ref_pill_remote,
            RefBadgeKind::Tag => styles.log_ref_pill_tag,
            RefBadgeKind::Overflow => styles.log_ref_pill_overflow,
        };
        let foreground = if badge.is_head {
            context.styles.text.accent
        } else {
            context.styles.text.body
        };
        let pill = node.child(index as u64 + 1);
        writer.container(pill, style, |writer| {
            writer.text_styled(pill.child(1), foreground, &label);
        });
        width_px += pill_width * 7.0 + 14.0;
    }
    width_px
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
