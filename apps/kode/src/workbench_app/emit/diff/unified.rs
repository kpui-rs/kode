// @author kongweiguang

//! Unified diff stream emission and shared line-truncation helper.

use kode_git::{DiffLine, DiffRow, DiffViewRow};
use kpui::prelude::{NodeKey, SlotWriter, StyleId};

use super::super::common::RenderContext;
use super::highlight;
use super::rows::{MAX_SINGLE_PANE_CHARS, emit_fold_bar};

/// Emits unified inline diff rows inside the active viewport window.
pub(super) fn emit_unified(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &crate::workbench_app::controller::DiffViewData,
    start: usize,
    window: usize,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    for row in diff.rows.iter().skip(start).take(window) {
        let node = parent.child(row.id().raw());
        match row {
            DiffViewRow::UnchangedFold {
                fold_id,
                line_count,
                expanded,
                ..
            } => emit_fold_bar(writer, context, node, *fold_id, *line_count, *expanded),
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
