// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded Side-by-Side (1:1), Top-Bottom, and Unified row emission with intraline highlights.

use std::borrow::Cow;

use kode_git::{DiffRow, DiffViewLayout, DiffViewRow};
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::common::RenderContext;
use super::highlight;
use super::panes::{
    EMPTY_SLICE, PaneEmit, cell_text, connector_style_for_row, emit_sbs_visual_row,
    row_intraline_highlights, split_row_panes, wrapped_row_key,
};
#[path = "rows_top_bottom.rs"]
mod rows_top_bottom;
#[path = "rows_wrap.rs"]
mod rows_wrap;
use self::rows_top_bottom::emit_top_bottom;
use super::unified::{UnifiedViewport, emit_unified, visual_row_count_wrapped};
use super::viewport::{format_clipped_display, wrap_line_segments};
use crate::workbench_app::controller::{DiffViewData, GitLogController};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::ListViewport;

const MAX_SIDE_BY_SIDE_CHARS: usize = 54;
pub(super) const MAX_SINGLE_PANE_CHARS: usize = 108;

/// Shared horizontal/vertical window parameters passed to diff row emitters.
#[derive(Clone, Copy)]
pub(super) struct StreamViewport {
    pub(super) start: usize,
    pub(super) limit: usize,
    pub(super) scroll_col: usize,
    pub(super) word_wrap: bool,
}

/// Dispatches viewport-windowed row emission while preserving snapshot-stable `DiffRowId` keys.
pub(super) fn emit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let window =
        GitLogController::visible_diff_rows(context.viewport.height.0, context.drawer, diff.layout);
    let start = diff.scroll_row.min(GitLogController::max_diff_scroll_row(
        diff.total_rows,
        window,
    ));
    let stream = StreamViewport {
        start,
        limit: window,
        scroll_col: diff.scroll_col,
        word_wrap: diff.word_wrap,
    };
    writer.container(parent, styles.diff_scroll, |writer| {
        if diff.rows.is_empty() {
            let msg = tr("git-diff-no-changes");
            writer.text_styled(parent.child(1), context.styles.text.dim, &msg);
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
    let total_visual = visual_row_count_wrapped(&diff.rows, diff.layout, stream.word_wrap);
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
            let ruler_marks = super::ribbons::collect_diff_ruler_marks(&diff.rows);
            let ruler_rects =
                super::ribbons::layout_diff_ruler_marks(&ruler_marks, diff.rows.len(), track_px);
            writer.container(parent.child(22), track_style, |writer| {
                super::ribbons::emit_ruler_ticks(writer, context, parent.child(22), &ruler_rects);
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
    let window = rows_wrap::visible_visual_window(&diff.rows, stream.start, stream.limit, |r| {
        rows_wrap::sbs_visual_span(r, stream.word_wrap, MAX_SIDE_BY_SIDE_CHARS)
    });
    let mut emitted = 0_usize;
    for (row_idx, seg_skip) in window {
        if emitted >= stream.limit {
            break;
        }
        let row = &diff.rows[row_idx];
        let base_id = row.id().raw();
        let visual_idx = emitted;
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
                visual_idx,
                content,
                *whitespace_ignored,
                stream,
                seg_skip,
                stream.limit.saturating_sub(emitted),
            ),
        };
    }
}

fn sbs_select_lines(diff: &DiffViewData, content: &DiffRow) -> (Option<kode_git::StageLine>, Option<kode_git::StageLine>) {
    if !(diff.can_stage_lines || diff.can_unstage_lines || diff.can_revert_lines) {
        return (None, None);
    }
    match content {
        DiffRow::Removed(l) => (Some(kode_git::StageLine::Old(l.line_number().saturating_sub(1) as usize)), None),
        DiffRow::Added(l) => (None, Some(kode_git::StageLine::New(l.line_number().saturating_sub(1) as usize))),
        DiffRow::Modified { old, new, .. } => (
            Some(kode_git::StageLine::Old(old.line_number().saturating_sub(1) as usize)),
            Some(kode_git::StageLine::New(new.line_number().saturating_sub(1) as usize)),
        ),
        DiffRow::Equal(_) | DiffRow::Gap => (None, None),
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
    seg_skip: usize,
    remaining: usize,
) -> usize {
    let styles = &context.styles.shell.git_diff;
    let (left, right, left_bg, right_bg) = split_row_panes(styles, content, whitespace_ignored);
    let (left_hl, right_hl) = row_intraline_highlights(styles, content, whitespace_ignored);
    let (left_sel_line, right_sel_line) = sbs_select_lines(diff, content);
    let left_selected = left_sel_line.is_some_and(|l| diff.selected_lines.contains(&l));
    let right_selected = right_sel_line.is_some_and(|l| diff.selected_lines.contains(&l));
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
                select_line: left_sel_line,
                selected: left_selected,
            },
            PaneEmit {
                cell: right,
                display: rd,
                slice: rs,
                bg_style: right_bg,
                highlights: &right_hl,
                show_number: true,
                select_line: right_sel_line,
                selected: right_selected,
            },
        );
        return 1;
    }
    let left_segs = wrap_line_segments(cell_text(left), MAX_SIDE_BY_SIDE_CHARS);
    let right_segs = wrap_line_segments(cell_text(right), MAX_SIDE_BY_SIDE_CHARS);
    let total_segs = left_segs.len().max(right_segs.len());
    let start_seg = seg_skip.min(total_segs);
    let count = total_segs.saturating_sub(start_seg).min(remaining);
    for seg_idx in start_seg..start_seg.saturating_add(count) {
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
                select_line: left_sel_line,
                selected: left_selected,
            },
            PaneEmit {
                cell: right,
                display: Cow::Borrowed(rs.text),
                slice: rs,
                bg_style: right_bg,
                highlights: &right_hl,
                show_number: seg_idx == 0,
                select_line: right_sel_line,
                selected: right_selected,
            },
        );
    }
    count
}

/// Emits one clickable v5 `24px` unchanged-fold bar with centered `↕` handle.
pub(super) fn emit_fold_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    fold_id: u64,
    line_count: u64,
    expanded: bool,
) {
    super::ribbons::emit_fold_bar_v5(
        writer,
        context,
        node,
        line_count,
        expanded,
        context.routes.diff_toggle_fold.bind(fold_id),
    );
}
