// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded Side-by-Side (1:1), Top-Bottom, and Unified row emission with intraline highlights.

use std::borrow::Cow;

use kode_git::{DiffRow, DiffViewLayout, DiffViewRow};
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::common::RenderContext;
use super::highlight;
use super::panes::{
    EMPTY_SLICE, PaneEmit, cell_text, connector_kind_style, connector_style_for_row, emit_pane,
    emit_sbs_visual_row, row_intraline_highlights, split_row_panes, wrapped_row_key,
};
use super::unified::{UnifiedViewport, emit_unified, visual_row_count};
use super::viewport::{format_clipped_display, wrap_line_segments};
use crate::workbench_app::controller::{DiffViewData, GitLogController};
use crate::workbench_app::shell_state::ListViewport;

const MAX_SIDE_BY_SIDE_CHARS: usize = 54;
pub(super) const MAX_SINGLE_PANE_CHARS: usize = 108;

/// Shared horizontal/vertical window parameters passed to diff row emitters.
#[derive(Clone, Copy)]
struct StreamViewport {
    start: usize,
    limit: usize,
    scroll_col: usize,
    word_wrap: bool,
}

#[derive(Clone, Copy)]
enum DiffPaneSide {
    Left,
    Right,
}

/// Dispatches viewport-windowed row emission while preserving snapshot-stable `DiffRowId` keys.
pub(super) fn emit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let vp_state = GitLogController::active_diff_viewport_state();
    let window =
        GitLogController::visible_diff_rows(context.viewport.height.0, context.drawer, diff.layout);
    let start = diff.scroll_row.min(GitLogController::max_diff_scroll_row(
        diff.total_rows,
        window,
    ));
    let stream = StreamViewport {
        start,
        limit: window,
        scroll_col: vp_state.scroll_col,
        word_wrap: vp_state.word_wrap,
    };
    writer.container(parent, styles.diff_scroll, |writer| {
        if diff.rows.is_empty() {
            writer.text_static(parent.child(1), context.styles.text.dim, "无差异");
            return;
        }
        if diff.layout == DiffViewLayout::SideBySide {
            emit_side_by_side_header(writer, context, diff, parent.child(18));
            writer.begin_container(parent.child(17), styles.diff_divider_h);
            writer.end();
        }
        emit_body_with_scrollbar(writer, context, diff, stream, parent);
    });
}

fn emit_body_with_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    stream: StreamViewport,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let total_visual = visual_row_count(&diff.rows, diff.layout);
    let vp = ListViewport::new(stream.start, stream.limit, 0, total_visual);
    let track_px = stream.limit as f32 * GitLogController::DIFF_ROW_HEIGHT_PX as f32;
    writer.container(parent.child(19), styles.diff_body_row, |writer| {
        let body = parent.child(20);
        writer.container(body, styles.diff_scroll, |writer| match diff.layout {
            DiffViewLayout::SideBySide => emit_side_by_side(writer, context, diff, stream, body),
            DiffViewLayout::TopBottom => emit_top_bottom(writer, context, diff, stream, body),
            DiffViewLayout::Unified => emit_unified(
                writer,
                context,
                diff,
                UnifiedViewport {
                    start: stream.start,
                    window: stream.limit,
                    scroll_col: stream.scroll_col,
                    word_wrap: stream.word_wrap,
                },
                body,
            ),
        });
        if let Some(track_style) = highlight::scrollbar_track_style(styles, vp, track_px) {
            writer.container(parent.child(22), track_style, |writer| {
                writer.begin_container(
                    parent.child(22).child(1),
                    context.styles.shell.dock.scrollbar_thumb,
                );
                writer.end();
            });
        }
    });
}

/// Emits a pinned 50/50 revision header bar matching the razor-straight 1px center divider.
fn emit_side_by_side_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.diff_header_row, |writer| {
        writer.container(node.child(1), styles.diff_half_header, |writer| {
            writer.text_styled(
                node.child(1).child(1),
                context.styles.text.muted,
                &diff.left_header,
            );
        });
        writer.begin_container(node.child(2), styles.diff_divider_v);
        writer.end();
        writer.container(node.child(3), styles.diff_half_header, |writer| {
            writer.text_styled(
                node.child(3).child(1),
                context.styles.text.muted,
                &diff.right_header,
            );
        });
    });
}

fn emit_side_by_side(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    stream: StreamViewport,
    parent: NodeKey,
) {
    let mut emitted = 0_usize;
    for (local_idx, row) in diff.rows.iter().skip(stream.start).enumerate() {
        if emitted >= stream.limit {
            break;
        }
        let base_id = row.id().raw();
        emitted += match row {
            DiffViewRow::UnchangedFold {
                fold_id,
                line_count,
                expanded,
                ..
            } => {
                emit_fold_bar(
                    writer,
                    context,
                    parent.child(base_id),
                    *fold_id,
                    *line_count,
                    *expanded,
                );
                1
            }
            DiffViewRow::Content {
                row: content,
                whitespace_ignored,
                ..
            } => emit_sbs_content_row(
                writer,
                context,
                diff,
                parent,
                base_id,
                local_idx,
                content,
                *whitespace_ignored,
                stream,
                stream.limit.saturating_sub(emitted),
            ),
        };
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Passes aligned row data and remaining viewport budget without heap allocation"
)]
fn emit_sbs_content_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
    base_id: u64,
    local_idx: usize,
    content: &DiffRow,
    whitespace_ignored: bool,
    stream: StreamViewport,
    remaining: usize,
) -> usize {
    let styles = &context.styles.shell.git_diff;
    let (left, right, left_bg, right_bg) = split_row_panes(styles, content, whitespace_ignored);
    let (left_hl, right_hl) = row_intraline_highlights(styles, content, whitespace_ignored);
    let divider_style = connector_style_for_row(styles, &diff.connectors, local_idx);
    if !stream.word_wrap {
        let (ld, ls) =
            format_clipped_display(cell_text(left), stream.scroll_col, MAX_SIDE_BY_SIDE_CHARS);
        let (rd, rs) =
            format_clipped_display(cell_text(right), stream.scroll_col, MAX_SIDE_BY_SIDE_CHARS);
        emit_sbs_visual_row(
            writer,
            context,
            parent.child(base_id),
            &diff.path,
            divider_style,
            PaneEmit {
                cell: left,
                display: ld,
                slice: ls,
                bg_style: left_bg,
                highlights: &left_hl,
                show_number: true,
            },
            PaneEmit {
                cell: right,
                display: rd,
                slice: rs,
                bg_style: right_bg,
                highlights: &right_hl,
                show_number: true,
            },
        );
        return 1;
    }
    let left_segs = wrap_line_segments(cell_text(left), MAX_SIDE_BY_SIDE_CHARS);
    let right_segs = wrap_line_segments(cell_text(right), MAX_SIDE_BY_SIDE_CHARS);
    let count = left_segs.len().max(right_segs.len()).min(remaining);
    for seg_idx in 0..count {
        let ls = left_segs.get(seg_idx).copied().unwrap_or(EMPTY_SLICE);
        let rs = right_segs.get(seg_idx).copied().unwrap_or(EMPTY_SLICE);
        emit_sbs_visual_row(
            writer,
            context,
            parent.child(wrapped_row_key(base_id, seg_idx)),
            &diff.path,
            divider_style,
            PaneEmit {
                cell: left,
                display: Cow::Borrowed(ls.text),
                slice: ls,
                bg_style: left_bg,
                highlights: &left_hl,
                show_number: seg_idx == 0,
            },
            PaneEmit {
                cell: right,
                display: Cow::Borrowed(rs.text),
                slice: rs,
                bg_style: right_bg,
                highlights: &right_hl,
                show_number: seg_idx == 0,
            },
        );
    }
    count
}

fn emit_top_bottom(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    stream: StreamViewport,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let top_node = parent.child(10);
    writer.container(top_node, styles.diff_scroll, |writer| {
        writer.container(top_node.child(1), styles.diff_fold_bar, |writer| {
            writer.text_styled(
                top_node.child(1).child(1),
                context.styles.text.muted,
                &diff.left_header,
            );
        });
        emit_single_side_stream(
            writer,
            context,
            top_node.child(2),
            diff,
            stream,
            DiffPaneSide::Left,
        );
    });
    emit_connector_strip(writer, context, diff, parent.child(11));
    let bot_node = parent.child(12);
    writer.container(bot_node, styles.diff_scroll, |writer| {
        writer.container(bot_node.child(1), styles.diff_fold_bar, |writer| {
            writer.text_styled(
                bot_node.child(1).child(1),
                context.styles.text.muted,
                &diff.right_header,
            );
        });
        emit_single_side_stream(
            writer,
            context,
            bot_node.child(2),
            diff,
            stream,
            DiffPaneSide::Right,
        );
    });
}

fn emit_connector_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    if diff.connectors.is_empty() {
        writer.begin_container(node, styles.diff_divider_h);
        writer.end();
        return;
    }
    writer.container(node, styles.diff_connector_bar, |writer| {
        for (idx, band) in diff.connectors.iter().enumerate() {
            writer.begin_container(
                node.child(idx as u64 + 1),
                connector_kind_style(styles, band.kind),
            );
            writer.end();
        }
    });
}

fn emit_single_side_stream(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    diff: &DiffViewData,
    stream: StreamViewport,
    side: DiffPaneSide,
) {
    let mut emitted = 0_usize;
    for row in diff.rows.iter().skip(stream.start) {
        if emitted >= stream.limit {
            break;
        }
        let base_id = row.id().raw();
        emitted += match row {
            DiffViewRow::UnchangedFold {
                fold_id,
                line_count,
                expanded,
                ..
            } => {
                emit_fold_bar(
                    writer,
                    context,
                    parent.child(base_id),
                    *fold_id,
                    *line_count,
                    *expanded,
                );
                1
            }
            DiffViewRow::Content {
                row: content,
                whitespace_ignored,
                ..
            } => emit_single_content_row(
                writer,
                context,
                parent,
                base_id,
                &diff.path,
                content,
                *whitespace_ignored,
                stream,
                side,
                stream.limit.saturating_sub(emitted),
            ),
        };
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Passes row payload and wrap budget directly without allocating a wrapper"
)]
fn emit_single_content_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    base_id: u64,
    path: &str,
    content: &DiffRow,
    whitespace_ignored: bool,
    stream: StreamViewport,
    side: DiffPaneSide,
    remaining: usize,
) -> usize {
    let styles = &context.styles.shell.git_diff;
    let (left, right, left_bg, right_bg) = split_row_panes(styles, content, whitespace_ignored);
    let (left_hl, right_hl) = row_intraline_highlights(styles, content, whitespace_ignored);
    let (cell, bg_style, highlights) = match side {
        DiffPaneSide::Left => (left, left_bg, left_hl),
        DiffPaneSide::Right => (right, right_bg, right_hl),
    };
    if !stream.word_wrap {
        let (display, slice) =
            format_clipped_display(cell_text(cell), stream.scroll_col, MAX_SINGLE_PANE_CHARS);
        emit_pane(
            writer,
            context,
            parent.child(base_id),
            path,
            PaneEmit {
                cell,
                display,
                slice,
                bg_style,
                highlights: &highlights,
                show_number: true,
            },
        );
        return 1;
    }
    let mut count = 0_usize;
    for (seg_idx, slice) in wrap_line_segments(cell_text(cell), MAX_SINGLE_PANE_CHARS)
        .into_iter()
        .enumerate()
    {
        if count >= remaining {
            break;
        }
        emit_pane(
            writer,
            context,
            parent.child(wrapped_row_key(base_id, seg_idx)),
            path,
            PaneEmit {
                cell,
                display: Cow::Borrowed(slice.text),
                slice,
                bg_style,
                highlights: &highlights,
                show_number: seg_idx == 0,
            },
        );
        count += 1;
    }
    count
}

/// Emits one clickable unchanged-fold bar styled with smooth hover feedback and pointer cursor.
pub(super) fn emit_fold_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    fold_id: u64,
    line_count: u64,
    expanded: bool,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.diff_fold_bar);
    writer.on_click(context.routes.diff_toggle_fold.bind(fold_id));
    let icon = if expanded {
        IconId::ChevronDown
    } else {
        IconId::ChevronRight
    };
    writer.icon(node.child(1), icon, context.styles.text.inherit_sm);
    let label = if expanded {
        format!("收起 {line_count} 行未更改")
    } else {
        format!("… {line_count} 行未更改 …")
    };
    writer.text_styled(node.child(2), context.styles.text.inherit_sm, &label);
    writer.end();
}
