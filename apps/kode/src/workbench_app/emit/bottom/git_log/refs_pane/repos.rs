// @author kongweiguang
#![deny(unsafe_code)]

//! Per-repository row renderer using deterministic `12x12` rounded color squares.

use kode_git::GitRefKind;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::RenderContext;
use super::super::repo_visuals::emit_repo_square;
use super::super::graph_icons::{apply_fixed_h, apply_fixed_w};
use super::super::graph_palette::repo_badge_color_in_workspace;
use super::super::GIT_LOG_COMMIT_ROW_HEIGHT_PX;
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;

/// Props for one per-repository branch tree header row.
pub(super) struct RepoHeaderProps<'a> {
    pub(super) repo_index: usize,
    pub(super) name: &'a str,
    pub(super) expanded: bool,
    pub(super) section: GitRefKind,
    pub(super) is_selected: bool,
    pub(super) workspace_names: &'a [String],
}

/// Emits one per-repo tree header row: `> [12x12 rounded color square] <repo-name>`.
pub(super) fn emit_repo_header_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: RepoHeaderProps<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    let color = repo_badge_color_in_workspace(props.name, props.workspace_names);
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
            .git_log_select_branch
            .bind(GitLogController::ref_repo_select_payload(props.repo_index, props.section)),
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
