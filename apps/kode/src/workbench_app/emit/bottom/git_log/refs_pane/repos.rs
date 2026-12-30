// @author kongweiguang
#![deny(unsafe_code)]

//! Per-repository row renderer using deterministic `12x12` rounded color squares.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::RenderContext;
use super::super::repo_visuals::emit_repo_square;
use super::super::winc_icons::{apply_fixed_h, apply_fixed_w};
use super::super::winc_palette::repo_badge_color;
use super::super::GIT_LOG_COMMIT_ROW_HEIGHT_PX;
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;

/// Props for one per-repository branch tree header row.
pub(super) struct RepoHeaderProps<'a> {
    pub(super) repo_index: usize,
    pub(super) name: &'a str,
    pub(super) expanded: bool,
    pub(super) is_selected: bool,
}

/// Emits one per-repo tree header row: `> [12x12 rounded color square] <repo-name>`.
pub(super) fn emit_repo_header_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: RepoHeaderProps<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    let color = repo_badge_color(props.name);
    writer.begin_container(
        node,
        if props.is_selected { styles.log_row_selected } else { styles.log_row },
    );
    apply_fixed_h(writer, GIT_LOG_COMMIT_ROW_HEIGHT_PX);
    writer.a11y(SemanticRole::ListItem, props.name);

    let indent = node.child(1);
    writer.begin_container(indent, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, 10.0);
    writer.end();

    let chev_btn = node.child(2);
    writer.begin_container(chev_btn, context.styles.shell.frame.fit_row);
    writer.on_click(
        context
            .routes
            .git_log_select_branch
            .bind(GitLogController::ref_repo_expand_payload(props.repo_index)),
    );
    let chev = if props.expanded {
        KodeIcon::ChevronDown.source()
    } else {
        KodeIcon::ChevronRight.source()
    };
    writer.icon_source(chev_btn.child(1), chev, context.styles.text.dim);
    writer.end();

    emit_repo_square(writer, node.child(3), context.styles.shell.frame.fit_row, 12.0, color);

    let label_btn = node.child(4);
    writer.begin_container(label_btn, context.styles.shell.frame.fit_row);
    writer.on_click(
        context
            .routes
            .commit_e2
            .bind(CommitE2Msg::SelectGitLogRepo(props.repo_index as u64).encode()),
    );
    let style = if props.is_selected {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.text_styled(label_btn.child(1), style, props.name);
    writer.end();
    writer.end();
}
