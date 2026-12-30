// @author kongweiguang

//! Collapsible `230px` Branch / Tag filter tree (`HEAD (Current Branch)`, `Local`, `Remote`, `Tags`)
//! supporting both grouped (`ref-2`) and per-repository (`ref-3`) modes.

mod repos;
mod rows;

use kode_core::i18n::ArgValue;
use kode_git::{GitRefEntry, GitRefKind};
use kpui::prelude::{NodeKey, SlotWriter};

use self::repos::{RepoHeaderProps, emit_repo_header_row};
use self::rows::{CollectRefRowsArgs, RefRow, collect_ref_rows};
#[cfg(test)]
use self::rows::ref_matches;
use super::super::super::common::{RenderContext, g3_action, spacer};
use super::graph_lanes_ui;
use super::repo_visuals::emit_filled_tag;
use super::winc_icons::{apply_fixed_h, apply_fixed_w, emit_star_mark};
use super::winc_palette::{AMBER_TAG_COLOR, collect_workspace_repo_names};
use super::{
    GIT_LOG_COMMIT_ROW_HEIGHT_PX, LOG_BRANCHES_WIDTH_PX, LOG_MINI_TOOLBAR_HEIGHT_PX, winc_palette,
};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::layout_prefs::GitPaneVisibility;
use crate::workbench_app::messages::G3Command;
use crate::workbench_app::shell_state::{DrawerMode, ListViewport, split_bottom_height};

const BRANCH_FOLDER_INDENT_PX: f32 = 14.0;
const REFS_ROW_PITCH_PX: f32 = GIT_LOG_COMMIT_ROW_HEIGHT_PX;

/// Emits the `230px` Branch / Tag filter tree with `26px` search bar and ultra-dense `22px` rows.
pub(super) fn emit_refs_pane(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let multi = &context.shell.w6.git_multi;
    let query = context.shell.w6.git_log_refs_filter.as_str();
    let workspace_names = collect_workspace_repo_names(context);
    let flat_rows = collect_ref_rows(CollectRefRowsArgs {
        refs: &data.refs,
        repos: &multi.repos,
        query,
        collapsed_mask: data.collapsed_ref_groups,
        group_by_repo: data.group_by_repo,
        origin_collapsed: data.origin_collapsed,
        expanded_repos: &data.expanded_log_repos,
        selected_repo_section: data.selected_repo_section,
    });
    let visible_rows = refs_visible_rows(context);
    let viewport = ListViewport::new(
        context.shell.w6.scroll.git_refs,
        visible_rows,
        0,
        flat_rows.len(),
    );
    let track_px = visible_rows as f32 * REFS_ROW_PITCH_PX;
    writer.begin_container(node, styles.log_refs_pane);
    let width = if let Some(w10) = context.w10 {
        let panes = GitPaneVisibility {
            refs_visible: !context.shell.git_tree_collapsed,
            details_visible: !context.shell.git_details_collapsed,
        };
        w10.layout_prefs
            .effective_git_refs_width(context.viewport.width.0, panes)
            .max(180.0)
    } else {
        LOG_BRANCHES_WIDTH_PX
    };
    if let Some(override_layout) = layout_override_fixed_w(width) {
        writer.set_layout_override(override_layout);
    }
    emit_refs_search(writer, context, node.child(1), query);
    writer.begin_container(node.child(4), styles.diff_divider_h);
    writer.end();
    if context.shell.git_options_open {
        emit_options_popover(writer, context, node.child(2));
    }
    emit_accessible_ref_count(writer, context, node.child(9), data.refs.len());
    emit_refs_body(writer, context, node.child(3), &flat_rows, &workspace_names, viewport, track_px);
    writer.end();
}

fn emit_refs_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    body: NodeKey,
    flat_rows: &[RefRow<'_>],
    workspace_names: &[String],
    viewport: ListViewport,
    track_px: f32,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(body, styles.diff_body_row, |writer| {
        let list = body.child(1);
        writer.container(list, styles.log_center_pane, |writer| {
            for row in &flat_rows[viewport.visible_range()] {
                match row {
                    RefRow::HeadCurrent => emit_head_current_row(writer, context, list.child(5)),
                    RefRow::Header { title, id, count, kind, collapsed } => {
                        emit_group_header(writer, context, list.child(*id), title, *count, *kind, *collapsed);
                    }
                    RefRow::RemoteOriginFolder { label, collapsed } => {
                        emit_origin_folder_row(writer, context, list.child(25), label, *collapsed);
                    }
                    RefRow::GroupedEntry { id, name, repos_suffix, kind, is_current, is_remote_origin, depth, first_ref_index } => {
                        emit_grouped_entry_row(writer, context, list.child(*id), GroupedRowProps {
                            name, repos_suffix, kind: *kind, is_current: *is_current, is_remote_origin: *is_remote_origin, depth: *depth, first_ref_index: *first_ref_index,
                        });
                    }
                    RefRow::RepoHeader { repo_index, name, expanded, section, is_selected } => {
                        let slot_id = match section { GitRefKind::Remote => 4_000 + *repo_index as u64, _ => 3_500 + *repo_index as u64 };
                        emit_repo_header_row(writer, context, list.child(slot_id), RepoHeaderProps {
                            repo_index: *repo_index,
                            name,
                            expanded: *expanded,
                            section: *section,
                            is_selected: *is_selected,
                            workspace_names,
                        });
                    }
                    RefRow::RepoBranchEntry { repo_index, branch_name, is_current, depth, id } => {
                        emit_repo_branch_row(writer, context, list.child(*id), *repo_index, branch_name, *is_current, *depth);
                    }
                    RefRow::Entry { index, entry, label, depth } => {
                        emit_ref_entry(writer, context, list.child(100 + *index as u64), *index, entry, label, *depth);
                    }
                }
            }
        });
        emit_refs_scrollbar(writer, context, body.child(2), viewport, track_px);
    });
}

fn emit_refs_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    viewport: ListViewport,
    track_px: f32,
) {
    let styles = &context.styles.shell.git_diff;
    let Some((top_px, thumb_px)) = viewport.scrollbar_thumb(track_px) else {
        return;
    };
    let travel = (track_px - thumb_px).max(1.0);
    let progress = (top_px / travel).clamp(0.0, 1.0);
    let track = if progress < 0.33 {
        styles.scroll_track_top
    } else if progress > 0.66 {
        styles.scroll_track_bot
    } else {
        styles.scroll_track_mid
    };
    writer.container(node, track, |writer| {
        writer.begin_container(node.child(1), context.styles.shell.dock.scrollbar_thumb);
        writer.end();
    });
}

fn emit_refs_search(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    query: &str,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_MINI_TOOLBAR_HEIGHT_PX);
    let input = node.child(1);
    writer.container(input, context.styles.shell.dock.input, |writer| {
        writer.icon_source(
            input.child(1),
            KodeIcon::Search.source(),
            context.styles.text.muted,
        );
        let trimmed = query.trim();
        let placeholder = tr("git-log-refs-search-placeholder");
        let clipped: String = trimmed.chars().take(80).collect();
        let (label, label_style) = if trimmed.is_empty() {
            (placeholder.as_str(), styles.log_filter_placeholder)
        } else {
            (clipped.as_str(), styles.log_filter_text)
        };
        writer.text_styled(input.child(2), label_style, label);
    });
    writer.end();
}

fn emit_accessible_ref_count(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    count: usize,
) {
    let heading = tr_args("git-log-refs-heading", &[("count", ArgValue::Int(count as i64))]);
    writer.container(node, context.styles.shell.git_diff.log_visually_hidden, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &heading);
    });
}

fn emit_head_current_row(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let selected = context.view.git_log.filter.branch.is_none()
        && context.view.git_log.selected_repo_section.is_none();
    writer.begin_container(node, if selected { styles.log_row_selected } else { styles.log_row });
    apply_fixed_h(writer, REFS_ROW_PITCH_PX);
    writer.on_click(g3_action(context, G3Command::GitLogClearFilters));
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, 10.0);
    writer.end();
    let label = tr("git-log-ref-head-current");
    writer.text_styled(
        node.child(2),
        if selected { context.styles.text.body } else { context.styles.text.muted },
        &label,
    );
    writer.end();
}

fn emit_group_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    _count: usize,
    kind: GitRefKind,
    collapsed: bool,
) {
    let styles = &context.styles.shell.git_diff;
    let chevron = if collapsed {
        KodeIcon::ChevronRight.source()
    } else {
        KodeIcon::ChevronDown.source()
    };
    writer.begin_container(node, styles.log_group_header);
    apply_fixed_h(writer, REFS_ROW_PITCH_PX);
    writer.on_click(
        context
            .routes
            .git_log_select_branch
            .bind(GitLogController::ref_group_collapse_payload(kind)),
    );
    writer.icon_source(node.child(1), chevron, context.styles.text.dim);
    writer.text_styled(node.child(2), context.styles.text.body, title);
    writer.end();
}

fn emit_origin_folder_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    collapsed: bool,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_row);
    apply_fixed_h(writer, REFS_ROW_PITCH_PX);
    writer.on_click(
        context
            .routes
            .git_log_select_branch
            .bind(GitLogController::ref_toggle_origin_payload()),
    );
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, 12.0);
    writer.end();
    let chev = if collapsed {
        KodeIcon::ChevronRight.source()
    } else {
        KodeIcon::ChevronDown.source()
    };
    writer.icon_source(node.child(2), chev, context.styles.text.dim);
    writer.icon_source(node.child(3), KodeIcon::Folder.source(), context.styles.text.muted);
    writer.text_styled(node.child(4), context.styles.text.body, label);
    writer.end();
}

struct GroupedRowProps<'a> {
    name: &'a str,
    repos_suffix: &'a str,
    kind: GitRefKind,
    is_current: bool,
    is_remote_origin: bool,
    depth: usize,
    first_ref_index: Option<usize>,
}

fn emit_grouped_entry_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: GroupedRowProps<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let selected = context.view.git_log.filter.branch.as_deref() == Some(props.name);
    writer.begin_container(node, if selected { styles.log_row_selected } else { styles.log_row });
    apply_fixed_h(writer, REFS_ROW_PITCH_PX);
    if let Some(ref_idx) = props.first_ref_index {
        writer.on_click(context.routes.git_log_select_branch.bind(ref_idx as u64));
    }
    let indent_px = 14.0 + props.depth as f32 * BRANCH_FOLDER_INDENT_PX;
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, indent_px);
    writer.end();
    if props.is_remote_origin {
        emit_star_mark(writer, node.child(2), context.styles.shell.frame.fit_row, true, AMBER_TAG_COLOR);
    } else {
        let mark_color = if props.is_current || props.kind == GitRefKind::Tag {
            AMBER_TAG_COLOR
        } else {
            palette.text_muted
        };
        emit_filled_tag(writer, node.child(2), context.styles.shell.frame.fit_row, mark_color, palette.bg);
    }
    let display_label = if props.repos_suffix.is_empty() {
        props.name.to_owned()
    } else {
        format!("{} {}", props.name, props.repos_suffix)
    };
    let text_style = if selected || props.is_current || props.is_remote_origin {
        styles.log_filter_text
    } else {
        styles.log_filter_placeholder
    };
    writer.text_styled(node.child(3), text_style, &display_label);
    writer.end();
}

fn emit_repo_branch_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    repo_index: usize,
    branch_name: &str,
    is_current: bool,
    depth: usize,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    writer.begin_container(node, styles.log_row);
    apply_fixed_h(writer, REFS_ROW_PITCH_PX);
    writer.on_click(
        context
            .routes
            .git_log_select_branch
            .bind(GitLogController::ref_repo_select_payload(repo_index, GitRefKind::Local)),
    );
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, 16.0 + depth as f32 * BRANCH_FOLDER_INDENT_PX);
    writer.end();
    emit_filled_tag(
        writer,
        node.child(2),
        context.styles.shell.frame.fit_row,
        if is_current { AMBER_TAG_COLOR } else { palette.text_muted },
        palette.bg,
    );
    writer.text_styled(
        node.child(3),
        if is_current { context.styles.text.body } else { context.styles.text.muted },
        branch_name,
    );
    writer.end();
}

fn emit_ref_entry(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    index: usize,
    entry: &GitRefEntry,
    label: &str,
    depth: usize,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let selected = context.view.git_log.filter.branch.as_deref() == Some(entry.name.as_str());
    writer.begin_container(node, if selected { styles.log_row_selected } else { styles.log_row });
    apply_fixed_h(writer, REFS_ROW_PITCH_PX);
    writer.on_click(context.routes.git_log_select_branch.bind(index as u64));
    let indent_px = 14.0 + depth as f32 * BRANCH_FOLDER_INDENT_PX;
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, indent_px);
    writer.end();
    let tag_color = if entry.is_current || entry.kind == GitRefKind::Tag {
        AMBER_TAG_COLOR
    } else {
        palette.text_muted
    };
    if entry.kind == GitRefKind::Remote {
        emit_star_mark(writer, node.child(2), context.styles.shell.frame.fit_row, true, AMBER_TAG_COLOR);
    } else {
        emit_filled_tag(writer, node.child(2), context.styles.shell.frame.fit_row, tag_color, palette.bg);
    }
    let shown = graph_lanes_ui::truncate_width(label, 28);
    writer.text_styled(
        node.child(3),
        if selected || entry.is_current { context.styles.text.body } else { context.styles.text.muted },
        &shown,
    );
    writer.end();
}

fn emit_options_popover(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let tree_mode = context.view.git_log.tree_mode;
    writer.container(node, styles.log_options_bar, |writer| {
        writer.container(node.child(1), context.styles.shell.frame.fit_row, |writer| {
            writer.text_styled(node.child(1).child(1), context.styles.text.title, &tr("git-log-options-title"));
            spacer(writer, context, node.child(1).child(2));
            let close = node.child(1).child(3);
            writer.begin_container(close, styles.log_chip);
            writer.on_click(g3_action(context, G3Command::GitLogToggleOptions));
            writer.text_styled(close.child(1), context.styles.text.muted, &tr("git-commit-close"));
            writer.end();
        });
        let group = node.child(3);
        let label = if tree_mode {
            tr("git-log-options-tree-on")
        } else {
            tr("git-log-options-tree-flat")
        };
        writer.begin_container(group, if tree_mode { styles.log_chip_active } else { styles.log_chip });
        writer.on_click(g3_action(context, G3Command::GitLogToggleTreeFlat));
        writer.text_styled(
            group.child(1),
            if tree_mode { context.styles.text.accent } else { context.styles.text.muted },
            &label,
        );
        writer.end();
    });
}

/// Counts flattened refs rows using default unfiltered grouped mode.
pub(crate) fn refs_row_count(refs: &[GitRefEntry]) -> usize {
    let empty_expanded = std::collections::BTreeSet::new();
    collect_ref_rows(CollectRefRowsArgs {
        refs,
        repos: &[],
        query: "",
        collapsed_mask: 0,
        group_by_repo: true,
        origin_collapsed: false,
        expanded_repos: &empty_expanded,
        selected_repo_section: None,
    })
    .len()
}

fn refs_visible_rows(context: &RenderContext<'_>) -> usize {
    let bottom_height = match context.drawer {
        DrawerMode::Hidden => 0.0,
        DrawerMode::Split => split_bottom_height(context.viewport.height.0, context.diff_toolbar),
    };
    let options_height = if context.shell.git_options_open { 68.0 } else { 0.0 };
    let available = (bottom_height - LOG_MINI_TOOLBAR_HEIGHT_PX - 30.0 - options_height)
        .max(REFS_ROW_PITCH_PX * 3.0);
    (available / REFS_ROW_PITCH_PX).floor().max(3.0) as usize
}

#[cfg(test)]
#[path = "refs_pane/tests.rs"]
mod tests;
