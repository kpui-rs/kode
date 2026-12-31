// @author kongweiguang
#![deny(unsafe_code)]

//! Unified diff stream emission with intraline highlights, horizontal scroll, and soft wrapping.

use std::borrow::Cow;

use kode_git::diff_engine::MovedLineMask;
use kode_git::{DiffLine, DiffRow, DiffViewLayout, DiffViewRow};
use kpui::prelude::{NodeKey, SlotWriter, StyleId, TextHighlight};

use super::super::common::RenderContext;
use super::gutter_widgets::emit_checkbox_slot;
use super::highlight;
use super::panes::{emit_moved_accent_strip, row_intraline_highlights, wrapped_row_key};
use super::rows::{MAX_SINGLE_PANE_CHARS, emit_fold_bar};
use super::viewport::{
    LineSlice, clip_highlights_to_slice, format_clipped_display, wrap_line_segments,
};

/// Window and wrapping configuration passed into the Unified diff stream emitter.
#[derive(Clone, Copy)]
pub(super) struct UnifiedViewport {
    pub(super) start: usize,
    pub(super) window: usize,
    pub(super) scroll_col: usize,
    pub(super) word_wrap: bool,
}

/// Counts physical emitted rows for `layout` (in `Unified`, each `Modified` pair emits 2 rows).
pub(crate) fn visual_row_count(rows: &[DiffViewRow], layout: DiffViewLayout) -> usize {
    if layout != DiffViewLayout::Unified {
        return rows.len();
    }
    rows.iter().map(unified_row_span).sum()
}

/// Counts physical visual rows accounting for soft word wrapping when `word_wrap` is enabled.
pub(crate) fn visual_row_count_wrapped(
    rows: &[DiffViewRow],
    layout: DiffViewLayout,
    word_wrap: bool,
) -> usize {
    if !word_wrap {
        return visual_row_count(rows, layout);
    }
    let wrap_cols = match layout {
        DiffViewLayout::SideBySide => 54_usize,
        DiffViewLayout::TopBottom | DiffViewLayout::Unified => MAX_SINGLE_PANE_CHARS,
    };
    rows.iter()
        .map(|row| match row {
            DiffViewRow::UnchangedFold { .. } => 1,
            DiffViewRow::Content { row: content, .. } => match (layout, content) {
                (_, DiffRow::Gap) if layout == DiffViewLayout::Unified => 0,
                (DiffViewLayout::SideBySide, DiffRow::Modified { old, new, .. }) => {
                    wrap_line_segments(old.text(), wrap_cols)
                        .len()
                        .max(wrap_line_segments(new.text(), wrap_cols).len())
                        .max(1)
                }
                (DiffViewLayout::Unified, DiffRow::Modified { old, new, .. }) => {
                    wrap_line_segments(old.text(), wrap_cols).len().max(1)
                        + wrap_line_segments(new.text(), wrap_cols).len().max(1)
                }
                (_, DiffRow::Added(line)) | (_, DiffRow::Removed(line)) => {
                    wrap_line_segments(line.text(), wrap_cols).len().max(1)
                }
                (_, DiffRow::Equal(line)) => {
                    wrap_line_segments(line.text(), wrap_cols).len().max(1)
                }
                (_, DiffRow::Modified { new, .. }) => {
                    wrap_line_segments(new.text(), wrap_cols).len().max(1)
                }
                _ => 1,
            },
        })
        .sum()
}

/// Maps a logical `DiffViewRow` index to its starting visual row offset under `layout`.
pub(crate) fn visual_row_offset(
    rows: &[DiffViewRow],
    logical_idx: usize,
    layout: DiffViewLayout,
) -> usize {
    visual_row_count(&rows[..logical_idx.min(rows.len())], layout)
}

const fn unified_row_span(row: &DiffViewRow) -> usize {
    match row {
        DiffViewRow::Content {
            row: DiffRow::Modified { .. },
            ..
        } => 2,
        DiffViewRow::Content {
            row: DiffRow::Gap, ..
        } => 0,
        _ => 1,
    }
}

/// Emits unified inline diff rows windowed by physical visual row offset (`start`, `window`).
pub(super) fn emit_unified(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &crate::workbench_app::controller::DiffViewData,
    moved: &MovedLineMask,
    vp: UnifiedViewport,
    parent: NodeKey,
) {
    let end = vp.start.saturating_add(vp.window);
    let mut cursor = 0_usize;
    let mut emitted = 0_usize;
    for (row_idx, row) in diff.rows.iter().enumerate() {
        let span = unified_row_span(row);
        if span == 0 {
            continue;
        }
        let next = cursor.saturating_add(span);
        if next <= vp.start {
            cursor = next;
            continue;
        }
        if cursor >= end || emitted >= vp.window {
            break;
        }
        let allow_line_select = diff.can_stage_lines || diff.can_unstage_lines || diff.can_revert_lines;
        let moved_flags = (moved.is_removed_moved(row_idx), moved.is_added_moved(row_idx));
        emitted += emit_unified_row(
            writer,
            context,
            diff,
            allow_line_select,
            moved_flags,
            row,
            parent.child(row.id().raw()),
            cursor,
            end,
            vp.window.saturating_sub(emitted),
            vp,
        );
        cursor = next;
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Passes row cursor bounds and viewport config without intermediate heap allocation"
)]
fn emit_unified_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &crate::workbench_app::controller::DiffViewData,
    allow_line_select: bool,
    moved_flags: (bool, bool),
    row: &DiffViewRow,
    node: NodeKey,
    cursor: usize,
    win_end: usize,
    remaining: usize,
    vp: UnifiedViewport,
) -> usize {
    let styles = &context.styles.shell.git_diff;
    let path = &diff.path;
    match row {
        DiffViewRow::UnchangedFold {
            fold_id,
            line_count,
            expanded,
            ..
        } => {
            emit_fold_bar(writer, context, node, *fold_id, *line_count, *expanded);
            1
        }
        DiffViewRow::Content {
            row: content @ DiffRow::Modified { old, new, .. },
            whitespace_ignored,
            ..
        } => {
            let (old_hl, new_hl) = row_intraline_highlights(styles, content, *whitespace_ignored);
            emit_unified_modified(
                writer,
                context,
                node,
                old,
                new,
                UnifiedModifiedCtx {
                    path,
                    allow_line_select,
                    selected_lines: &diff.selected_lines,
                    whitespace_ignored: *whitespace_ignored,
                    old_moved: moved_flags.0,
                    new_moved: moved_flags.1,
                    row_start: cursor,
                    win_end,
                    remaining,
                    vp,
                    old_highlights: &old_hl,
                    new_highlights: &new_hl,
                },
            )
        }
        DiffViewRow::Content {
            row: content,
            whitespace_ignored,
            ..
        } => emit_unified_content(
            writer,
            context,
            node,
            path,
            UnifiedRowFlags {
                allow_line_select,
                whitespace_ignored: *whitespace_ignored,
                old_moved: moved_flags.0,
                new_moved: moved_flags.1,
            },
            &diff.selected_lines,
            content,
            vp,
            remaining,
        ),
    }
}

struct UnifiedModifiedCtx<'a> {
    path: &'a str,
    allow_line_select: bool,
    selected_lines: &'a std::collections::BTreeSet<kode_git::StageLine>,
    whitespace_ignored: bool,
    old_moved: bool,
    new_moved: bool,
    row_start: usize,
    win_end: usize,
    remaining: usize,
    vp: UnifiedViewport,
    old_highlights: &'a [TextHighlight],
    new_highlights: &'a [TextHighlight],
}

fn emit_unified_modified(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    old: &DiffLine,
    new: &DiffLine,
    ctx: UnifiedModifiedCtx<'_>,
) -> usize {
    let styles = &context.styles.shell.git_diff;
    let pick = |active: StyleId| if ctx.whitespace_ignored { styles.diff_row } else { active };
    let mut emitted = 0_usize;
    if ctx.row_start >= ctx.vp.start && ctx.row_start < ctx.win_end && emitted < ctx.remaining {
        let sel = ctx.selected_lines.contains(&kode_git::StageLine::Old(old.line_number().saturating_sub(1) as usize));
        emitted += emit_unified_line_entry(
            writer,
            context,
            UnifiedLine { node: node.child(1), path: ctx.path, allow_line_select: ctx.allow_line_select, selected: sel, is_moved: ctx.old_moved, marker: "-", line_number: old.line_number(), line: old, bg_style: pick(styles.diff_row_del), highlights: ctx.old_highlights, vp: ctx.vp, remaining: ctx.remaining.saturating_sub(emitted) },
        );
    }
    let second = ctx.row_start.saturating_add(1);
    if second >= ctx.vp.start && second < ctx.win_end && emitted < ctx.remaining {
        let sel = ctx.selected_lines.contains(&kode_git::StageLine::New(new.line_number().saturating_sub(1) as usize));
        emitted += emit_unified_line_entry(
            writer,
            context,
            UnifiedLine { node: node.child(2), path: ctx.path, allow_line_select: ctx.allow_line_select, selected: sel, is_moved: ctx.new_moved, marker: "+", line_number: new.line_number(), line: new, bg_style: pick(styles.diff_row_add), highlights: ctx.new_highlights, vp: ctx.vp, remaining: ctx.remaining.saturating_sub(emitted) },
        );
    }
    emitted
}

#[derive(Clone, Copy)]
struct UnifiedRowFlags {
    allow_line_select: bool,
    whitespace_ignored: bool,
    old_moved: bool,
    new_moved: bool,
}

#[allow(clippy::too_many_arguments, reason = "Passes unified viewport config without extra allocations")]
fn emit_unified_content(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, path: &str, flags: UnifiedRowFlags, selected_lines: &std::collections::BTreeSet<kode_git::StageLine>, content: &DiffRow, vp: UnifiedViewport, remaining: usize) -> usize {
    let styles = &context.styles.shell.git_diff;
    let pick = |active: StyleId| if flags.whitespace_ignored { styles.diff_row } else { active };
    match content {
        DiffRow::Equal(line) => emit_unified_line_entry(
            writer, context, UnifiedLine { node, path, allow_line_select: false, selected: false, is_moved: false, marker: " ", line_number: line.new_line_number(), line, bg_style: styles.diff_row, highlights: &[], vp, remaining },
        ),
        DiffRow::Added(line) => {
            let sel = selected_lines.contains(&kode_git::StageLine::New(line.line_number().saturating_sub(1) as usize));
            emit_unified_line_entry(writer, context, UnifiedLine { node, path, allow_line_select: flags.allow_line_select, selected: sel, is_moved: flags.new_moved, marker: "+", line_number: line.line_number(), line, bg_style: pick(styles.diff_row_add), highlights: &[], vp, remaining })
        }
        DiffRow::Removed(line) => {
            let sel = selected_lines.contains(&kode_git::StageLine::Old(line.line_number().saturating_sub(1) as usize));
            emit_unified_line_entry(writer, context, UnifiedLine { node, path, allow_line_select: flags.allow_line_select, selected: sel, is_moved: flags.old_moved, marker: "-", line_number: line.line_number(), line, bg_style: pick(styles.diff_row_del), highlights: &[], vp, remaining })
        }
        DiffRow::Modified { .. } | DiffRow::Gap => 0,
    }
}

struct UnifiedLine<'a> {
    node: NodeKey,
    path: &'a str,
    allow_line_select: bool,
    selected: bool,
    is_moved: bool,
    marker: &'a str,
    line_number: u64,
    line: &'a DiffLine,
    bg_style: StyleId,
    highlights: &'a [TextHighlight],
    vp: UnifiedViewport,
    remaining: usize,
}

fn emit_unified_line_entry(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    item: UnifiedLine<'_>,
) -> usize {
    if item.remaining == 0 {
        return 0;
    }
    if !item.vp.word_wrap {
        let (display, slice) =
            format_clipped_display(item.line.text(), item.vp.scroll_col, MAX_SINGLE_PANE_CHARS);
        emit_unified_segment(writer, context, &item, item.node, &display, slice, true);
        return 1;
    }
    let mut count = 0_usize;
    for (seg_idx, slice) in wrap_line_segments(item.line.text(), MAX_SINGLE_PANE_CHARS)
        .into_iter()
        .enumerate()
    {
        if count >= item.remaining {
            break;
        }
        let seg_node = if seg_idx == 0 {
            item.node
        } else {
            item.node.child(wrapped_row_key(0x55aa, seg_idx))
        };
        let display = Cow::Borrowed(slice.text);
        emit_unified_segment(
            writer,
            context,
            &item,
            seg_node,
            &display,
            slice,
            seg_idx == 0,
        );
        count += 1;
    }
    count
}

fn emit_unified_segment(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    item: &UnifiedLine<'_>,
    node: NodeKey,
    display_text: &str,
    slice: LineSlice<'_>,
    first_segment: bool,
) {
    let styles = &context.styles.shell.git_diff;
    let clipped_hl = clip_highlights_to_slice(&slice, item.highlights);
    writer.container(node, item.bg_style, |writer| {
        if item.is_moved {
            emit_moved_accent_strip(writer, context, node.child(5));
        }
        if item.allow_line_select {
            let toggle_action = first_segment
                .then(|| match item.marker {
                    "+" => Some(kode_git::StageLine::New(item.line_number.saturating_sub(1) as usize)),
                    "-" => Some(kode_git::StageLine::Old(item.line_number.saturating_sub(1) as usize)),
                    _ => None,
                })
                .flatten()
                .map(|line| {
                    use crate::workbench_app::emit::project::commit::actions::{
                        CommitE2Msg, branch_actions::encode_stage_line,
                    };
                    context.routes.commit_e2.bind(CommitE2Msg::DiffToggleLine(encode_stage_line(line, false)).encode())
                });
            let label = format!("line {}", item.line_number);
            emit_checkbox_slot(writer, context, node.child(4), item.selected, toggle_action, &label);
        }
        writer.begin_container(node.child(1), styles.diff_gutter);
        let num = if first_segment { item.line_number.to_string() } else { String::new() };
        // Use body foreground on tinted add/del rows so all 12 themes clear WCAG AA (>= 4.5:1).
        let line_num_style = match item.marker {
            "+" | "-" => context.styles.text.body,
            _ => context.styles.text.gutter_dim,
        };
        writer.text_styled(node.child(1).child(1), line_num_style, &num);
        writer.end();
        // Use body foreground for +/- markers so tinted row backgrounds never drop below 4.5:1.
        let marker_style = match item.marker {
            "+" | "-" => context.styles.text.body,
            _ => context.styles.text.dim,
        };
        let marker = if first_segment { item.marker } else { " " };
        writer.text_styled(node.child(2), marker_style, marker);
        writer.container(node.child(3), styles.diff_pane, |writer| {
            highlight::emit_highlighted_code_with_highlights(
                writer,
                node.child(3).child(1),
                item.path,
                display_text,
                slice.text,
                &context.styles.syntax,
                &clipped_hl,
            );
        });
    });
}

/// Truncates a code line cleanly by Unicode scalar count with an ellipsis when overflowing.
#[cfg(test)]
pub(super) fn truncate_line(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars.saturating_sub(1)).collect();
    if chars.next().is_none() || (max_chars > 0 && chars.next().is_none()) {
        return text.to_owned();
    }
    format!("{prefix}…")
}

#[cfg(test)]
#[path = "unified_wcag_tests.rs"]
mod wcag_tests;

#[cfg(test)]
mod tests {
    use super::truncate_line;

    #[test]
    fn truncate_line_preserves_exact_boundary_and_truncates_overflow() {
        let exact = "a".repeat(54);
        assert_eq!(truncate_line(&exact, 54), exact);
        assert_eq!(truncate_line(&"b".repeat(53), 54).len(), 53);
        let over = truncate_line(&"c".repeat(55), 54);
        assert!(over.ends_with('…') && over.chars().count() == 54);
        assert_eq!(truncate_line("", 0), "");
        assert_eq!(truncate_line("x", 0), "…");
        assert_eq!(truncate_line("x", 1), "x");
        assert_eq!(truncate_line("xy", 1), "…");
        assert_eq!(truncate_line("你好世界", 4), "你好世界");
        assert_eq!(truncate_line("你好世界啊", 4), "你好世…");
    }
}
