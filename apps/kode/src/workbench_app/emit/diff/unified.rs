// @author kongweiguang

//! Unified diff stream emission and shared line-truncation helper.

use kode_git::{DiffLine, DiffRow, DiffViewLayout, DiffViewRow};
use kpui::prelude::{NodeKey, SlotWriter, StyleId};

use super::super::common::RenderContext;
use super::highlight;
use super::rows::{MAX_SINGLE_PANE_CHARS, emit_fold_bar};

/// Counts physical emitted rows for `layout` (in `Unified`, each `Modified` pair emits 2 rows).
pub(crate) fn visual_row_count(rows: &[DiffViewRow], layout: DiffViewLayout) -> usize {
    if layout != DiffViewLayout::Unified {
        return rows.len();
    }
    rows.iter()
        .map(|row| match row {
            DiffViewRow::Content {
                row: DiffRow::Modified { .. },
                ..
            } => 2,
            DiffViewRow::Content {
                row: DiffRow::Gap, ..
            } => 0,
            _ => 1,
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

/// Emits unified inline diff rows windowed by physical visual row offset (`start`, `window`).
pub(super) fn emit_unified(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &crate::workbench_app::controller::DiffViewData,
    start: usize,
    window: usize,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let end = start.saturating_add(window);
    let mut cursor = 0_usize;
    for row in &diff.rows {
        let span = match row {
            DiffViewRow::Content {
                row: DiffRow::Modified { .. },
                ..
            } => 2,
            DiffViewRow::Content {
                row: DiffRow::Gap, ..
            } => 0,
            _ => 1,
        };
        if span == 0 {
            continue;
        }
        let next = cursor.saturating_add(span);
        if next <= start {
            cursor = next;
            continue;
        }
        if cursor >= end {
            break;
        }
        let node = parent.child(row.id().raw());
        match row {
            DiffViewRow::UnchangedFold {
                fold_id,
                line_count,
                expanded,
                ..
            } => emit_fold_bar(writer, context, node, *fold_id, *line_count, *expanded),
            DiffViewRow::Content {
                row: DiffRow::Modified { old, new, .. },
                whitespace_ignored,
                ..
            } => emit_unified_modified(
                writer,
                context,
                node,
                old,
                new,
                UnifiedModifiedCtx {
                    path: &diff.path,
                    whitespace_ignored: *whitespace_ignored,
                    row_start: cursor,
                    win_start: start,
                    win_end: end,
                },
                styles,
            ),
            DiffViewRow::Content {
                row: content,
                whitespace_ignored,
                ..
            } => emit_unified_content(
                writer,
                context,
                node,
                &diff.path,
                content,
                *whitespace_ignored,
                styles,
            ),
        }
        cursor = next;
    }
}

struct UnifiedModifiedCtx<'a> {
    path: &'a str,
    whitespace_ignored: bool,
    row_start: usize,
    win_start: usize,
    win_end: usize,
}

fn emit_unified_modified(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    old: &DiffLine,
    new: &DiffLine,
    ctx: UnifiedModifiedCtx<'_>,
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
) {
    let pick = |active: StyleId| {
        if ctx.whitespace_ignored {
            styles.diff_row
        } else {
            active
        }
    };
    if ctx.row_start >= ctx.win_start && ctx.row_start < ctx.win_end {
        emit_unified_line(
            writer,
            context,
            UnifiedLine {
                node: node.child(1),
                path: ctx.path,
                marker: "-",
                line_number: old.line_number(),
                line: old,
                bg_style: pick(styles.diff_row_del),
            },
        );
    }
    let second = ctx.row_start.saturating_add(1);
    if second >= ctx.win_start && second < ctx.win_end {
        emit_unified_line(
            writer,
            context,
            UnifiedLine {
                node: node.child(2),
                path: ctx.path,
                marker: "+",
                line_number: new.line_number(),
                line: new,
                bg_style: pick(styles.diff_row_add),
            },
        );
    }
}

fn emit_unified_content(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
    content: &DiffRow,
    whitespace_ignored: bool,
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
) {
    let pick = |active: StyleId| {
        if whitespace_ignored {
            styles.diff_row
        } else {
            active
        }
    };
    let single = |w: &mut SlotWriter, n: NodeKey, m: &str, num: u64, line: &DiffLine, bg| {
        emit_unified_line(
            w,
            context,
            UnifiedLine {
                node: n,
                path,
                marker: m,
                line_number: num,
                line,
                bg_style: bg,
            },
        );
    };
    match content {
        DiffRow::Equal(line) => single(
            writer,
            node,
            " ",
            line.new_line_number(),
            line,
            styles.diff_row,
        ),
        DiffRow::Added(line) => single(
            writer,
            node,
            "+",
            line.line_number(),
            line,
            pick(styles.diff_row_add),
        ),
        DiffRow::Removed(line) => single(
            writer,
            node,
            "-",
            line.line_number(),
            line,
            pick(styles.diff_row_del),
        ),
        DiffRow::Modified { old, new, .. } => {
            single(
                writer,
                node.child(1),
                "-",
                old.line_number(),
                old,
                pick(styles.diff_row_del),
            );
            single(
                writer,
                node.child(2),
                "+",
                new.line_number(),
                new,
                pick(styles.diff_row_add),
            );
        }
        DiffRow::Gap => {}
    }
}

struct UnifiedLine<'a> {
    node: NodeKey,
    path: &'a str,
    marker: &'a str,
    line_number: u64,
    line: &'a DiffLine,
    bg_style: StyleId,
}

fn emit_unified_line(writer: &mut SlotWriter, context: &RenderContext<'_>, item: UnifiedLine<'_>) {
    let styles = &context.styles.shell.git_diff;
    writer.container(item.node, item.bg_style, |writer| {
        writer.container(item.node.child(1), styles.diff_gutter, |writer| {
            let num = item.line_number.to_string();
            writer.text_styled(
                item.node.child(1).child(1),
                context.styles.text.gutter_dim,
                &num,
            );
        });
        let marker_style = match item.marker {
            "+" => context.styles.text.git_a,
            "-" => context.styles.text.git_d,
            _ => context.styles.text.dim,
        };
        writer.text_styled(item.node.child(2), marker_style, item.marker);
        writer.container(item.node.child(3), styles.diff_pane, |writer| {
            let clipped = truncate_line(item.line.text(), MAX_SINGLE_PANE_CHARS);
            highlight::emit_highlighted_code(
                writer,
                item.node.child(3).child(1),
                item.path,
                &clipped,
                &context.styles.syntax,
            );
        });
    });
}

/// Truncates a code line cleanly by Unicode scalar count with an ellipsis when overflowing.
pub(super) fn truncate_line(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars.saturating_sub(1)).collect();
    if chars.next().is_none() || (max_chars > 0 && chars.next().is_none()) {
        return text.to_owned();
    }
    format!("{prefix}…")
}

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
