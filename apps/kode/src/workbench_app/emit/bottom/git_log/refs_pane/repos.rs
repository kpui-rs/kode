// @author kongweiguang
#![deny(unsafe_code)]

//! Winc-style multi-repository selector section rendered at the top of the Git Log Branches pane.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::{RenderContext, spacer};
use super::super::winc_icons::{apply_fixed_h, apply_fixed_size, apply_fixed_w, emit_check_mark};
use super::super::{GIT_LOG_COMMIT_ROW_HEIGHT_PX, winc_palette};
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
use crate::workbench_app::i18n::tr;

/// Emits a compact `Repositories` group listing every discovered repo for instant async switching.
pub(super) fn emit_repo_selector(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    if !multi.is_multi_repo() {
        return;
    }
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let badge_styles = &context.styles.shell.project_badges;
    let selected_idx = multi.log_filter_repo_index.or(multi.active_index);

    writer.begin_container(node, styles.log_group_header);
    writer.text_styled(node.child(1), context.styles.text.dim, &tr("git-log-ref-repositories"));
    spacer(writer, context, node.child(2));
    let count_str = multi.repos.len().to_string();
    writer.container(node.child(3), styles.log_ref_pill_overflow, |writer| {
        writer.text_styled(node.child(3).child(1), context.styles.text.muted, &count_str);
    });
    writer.end();

    for repo in &multi.repos {
        let row = node.child(10 + repo.index as u64);
        let is_selected = selected_idx == Some(repo.index);
        writer.begin_container(
            row,
            if is_selected {
                styles.log_row_selected
            } else {
                styles.log_row
            },
        );
        apply_fixed_h(writer, GIT_LOG_COMMIT_ROW_HEIGHT_PX);
        writer.on_click(
            context
                .routes
                .commit_e2
                .bind(CommitE2Msg::SelectGitLogRepo(repo.index as u64).encode()),
        );
        writer.a11y(SemanticRole::ListItem, &repo.name);

        let pad = row.child(1);
        writer.begin_container(pad, context.styles.shell.frame.fit_row);
        apply_fixed_w(writer, 10.0);
        writer.end();

        let badge = &badge_styles[usize::from(repo.color_slot) % badge_styles.len()];
        let swatch = row.child(2);
        writer.begin_container(swatch, badge.container);
        apply_fixed_size(writer, 8.0, 8.0);
        writer.end();

        let name_style = if is_selected {
            context.styles.text.body
        } else {
            context.styles.text.muted
        };
        writer.text_styled(row.child(3), name_style, &repo.name);
        spacer(writer, context, row.child(4));
        if is_selected {
            emit_check_mark(
                writer,
                row.child(5),
                context.styles.shell.frame.fit_row,
                palette.accent,
            );
        } else if !repo.branch.is_empty() {
            writer.text_styled(row.child(5), context.styles.text.dim, &repo.branch);
        }
        writer.end();
    }

    writer.begin_container(node.child(999), styles.diff_divider_h);
    writer.end();
}
