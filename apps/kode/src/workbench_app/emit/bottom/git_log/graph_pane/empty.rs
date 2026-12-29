// @author kongweiguang

//! Centered empty-state surface spanning the combined Git Log list + details area.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::super::common::{RenderContext, spacer};
use super::super::popups::{GitLogW9Routes, emit_repo_op_banner};
use super::filter_bar::emit_filter_bar;
use crate::workbench_app::i18n::tr;

/// Emits the combined centered empty state spanning the list + details area (`git-empty.dark.png`).
pub(super) fn emit_combined_empty(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
    list_w: f32,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.container(node, styles.log_center_pane, |writer| {
        if context.shell.git_filter_bar_open {
            emit_filter_bar(writer, context, node.child(1), routes, list_w);
            writer.begin_container(node.child(2), styles.diff_divider_h);
            writer.end();
        }
        if let Some(banner) = data.repo_op_banner.as_ref() {
            emit_repo_op_banner(writer, context, node.child(9), banner, routes);
        }
        let (title, detail) = if data.loading {
            (tr("git-log-loading"), None)
        } else if !data.available {
            (
                tr("git-log-open-repo"),
                Some("Select a Git repository folder to inspect commits.".to_owned()),
            )
        } else if data.active_filter_count > 0 {
            (
                tr("git-log-no-matches"),
                Some("Try adjusting or clearing the active filters.".to_owned()),
            )
        } else {
            (
                "No commits yet".to_owned(),
                Some("Create your first commit in the Commit panel.".to_owned()),
            )
        };
        let centered_style = context.styles.shell.frame.spacer;
        writer.begin_container(node.child(4), centered_style);
        writer.end();
        let box_node = node.child(5);
        writer.container(box_node, context.styles.shell.frame.fit_row, |writer| {
            spacer(writer, context, box_node.child(1));
            let col = box_node.child(2);
            writer.container(col, styles.log_center_pane, |writer| {
                writer.text_styled(col.child(1), context.styles.text.muted, &title);
                if let Some(detail_text) = detail.as_deref() {
                    writer.text_styled(col.child(2), context.styles.text.dim, detail_text);
                }
            });
            spacer(writer, context, box_node.child(3));
        });
        writer.begin_container(node.child(6), centered_style);
        writer.end();
    });
}
