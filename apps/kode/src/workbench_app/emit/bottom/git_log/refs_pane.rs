// @author kongweiguang

//! 1:1 Winc `200px` Branches pane: aligned `36px` search header, `Favorites`/`Recent`/`Other`/
//! `Remote`/`Tags` groups with right count pills, no `HEAD` section, accent checkmark,
//! `/`-split folder indentation (`14px`, no vertical guides), and amber favorite stars.

mod repos;
mod rows;

use kode_core::i18n::ArgValue;
use kode_git::{GitRefEntry, GitRefKind};
use kpui::prelude::{NodeKey, SlotWriter};

use self::rows::{RefRow, collect_ref_rows_winc};
#[cfg(test)]
use self::rows::ref_matches;
use super::super::super::common::{RenderContext, g3_action, spacer};
use super::graph_lanes_ui;
use super::winc_icons::{
    WincRefMark, apply_fixed_h, apply_fixed_w, emit_check_mark, emit_ref_mark, emit_star_mark,
};
use super::{
    GIT_LOG_COMMIT_ROW_HEIGHT_PX, LOG_BRANCHES_WIDTH_PX, LOG_HEADER_HEIGHT_PX, winc_palette,
};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::layout_prefs::GitPaneVisibility;
use crate::workbench_app::messages::G3Command;
use crate::workbench_app::shell_state::{DrawerMode, ListViewport, split_bottom_height};

/// Winc compact folder indentation per `/` nesting level (logical pixels).
const BRANCH_FOLDER_INDENT_PX: f32 = 14.0;
/// Row pitch synchronized with `GIT_LOG_COMMIT_ROW_HEIGHT_PX`.
const REFS_ROW_PITCH_PX: f32 = GIT_LOG_COMMIT_ROW_HEIGHT_PX;

/// Emits the Winc `200px` Branches pane with aligned `36px` header and hierarchical ref groups.
pub(super) fn emit_refs_pane(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let query = context.shell.w6.git_log_refs_filter.as_str();
    let favorites = &context.shell.w6.branch_prefs.favorites;
    let recent = &context.shell.w6.branch_prefs.recent;
    let flat_rows =
        collect_ref_rows_winc(&data.refs, query, data.collapsed_ref_groups, favorites, recent);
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
            .max(140.0)
    } else {
        LOG_BRANCHES_WIDTH_PX
    };
    if let Some(override_layout) = layout_override_fixed_w(width) {
        writer.set_layout_override(override_layout);
    }
    emit_refs_search(writer, context, node.child(1), query);
    writer.begin_container(node.child(4), styles.diff_divider_h);
    writer.end();
    if context.shell.w6.git_multi.is_multi_repo() {
        repos::emit_repo_selector(writer, context, node.child(5));
    }
    if context.shell.git_options_open {
        emit_options_popover(writer, context, node.child(2));
    }
    emit_accessible_ref_count(writer, context, node.child(9), data.refs.len());
    emit_refs_body(writer, context, node.child(3), &flat_rows, viewport, track_px);
    writer.end();
}

/// Emits the virtualized refs list and proportional scrollbar thumb.
fn emit_refs_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    body: NodeKey,
    flat_rows: &[RefRow<'_>],
    viewport: ListViewport,
    track_px: f32,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(body, styles.diff_body_row, |writer| {
        let list = body.child(1);
        writer.container(list, styles.log_center_pane, |writer| {
            let pad = list.child(1);
            writer.begin_container(pad, context.styles.shell.frame.fit_row);
            apply_fixed_h(writer, 4.0);
            writer.end();
            for row in &flat_rows[viewport.visible_range()] {
                match row {
                    RefRow::Header {
                        title,
                        id,
                        count,
                        kind,
                        collapsed,
                    } => emit_group_header(
                        writer,
                        context,
                        list.child(*id),
                        title,
                        *count,
                        *kind,
                        *collapsed,
                    ),
                    RefRow::Folder { label, depth, id } => {
                        emit_folder_row(writer, context, list.child(*id), label, *depth);
                    }
                    RefRow::Entry {
                        index,
                        entry,
                        label,
                        depth,
                        is_favorite,
                    } => emit_ref_entry(
                        writer,
                        context,
                        list.child(100 + *index as u64),
                        RefEntryProps {
                            index: *index,
                            entry,
                            label,
                            depth: *depth,
                            is_favorite: *is_favorite,
                        },
                    ),
                }
            }
        });
        if let Some((top_px, thumb_px)) = viewport.scrollbar_thumb(track_px) {
            let travel = (track_px - thumb_px).max(1.0);
            let progress = (top_px / travel).clamp(0.0, 1.0);
            let track = if progress < 0.33 {
                styles.scroll_track_top
            } else if progress > 0.66 {
                styles.scroll_track_bot
            } else {
                styles.scroll_track_mid
            };
            writer.container(body.child(2), track, |writer| {
                writer.begin_container(
                    body.child(2).child(1),
                    context.styles.shell.dock.scrollbar_thumb,
                );
                writer.end();
            });
        }
    });
}

/// Emits the aligned `36px` branch search header matching `list_header` and `details_header`.
fn emit_refs_search(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    query: &str,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_HEADER_HEIGHT_PX);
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

/// Keeps an accessible ref-count summary without occupying a visual header banner.
fn emit_accessible_ref_count(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    count: usize,
) {
    let heading = tr_args(
        "git-log-refs-heading",
        &[("count", ArgValue::Int(count as i64))],
    );
    writer.container(
        node,
        context.styles.shell.git_diff.log_visually_hidden,
        |writer| {
            writer.text_styled(node.child(1), context.styles.text.dim, &heading);
        },
    );
}

/// Emits a Winc collapsible group header: chevron + dim label + right-aligned count pill.
fn emit_group_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    count: usize,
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
    writer.on_click(
        context
            .routes
            .git_log_select_branch
            .bind(GitLogController::ref_group_collapse_payload(kind)),
    );
    writer.icon_source(node.child(1), chevron, context.styles.text.dim);
    writer.text_styled(node.child(2), context.styles.text.dim, title);
    spacer(writer, context, node.child(3));
    let count_str = count.to_string();
    writer.container(node.child(4), styles.log_ref_pill_overflow, |writer| {
        writer.text_styled(node.child(4).child(1), context.styles.text.muted, &count_str);
    });
    writer.end();
}

/// Emits a compact `/`-split folder row (`14px` indent per depth, NO vertical guides).
fn emit_folder_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    depth: usize,
) {
    let styles = &context.styles.shell.git_diff;
    let indent_px = 14.0 + depth as f32 * BRANCH_FOLDER_INDENT_PX;
    writer.begin_container(node, styles.log_row);
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, indent_px);
    writer.end();
    writer.icon_source(
        node.child(2),
        KodeIcon::ChevronDown.source(),
        context.styles.text.dim,
    );
    writer.icon_source(
        node.child(3),
        KodeIcon::FolderOpen.source(),
        context.styles.text.muted,
    );
    let shown = graph_lanes_ui::truncate_width(label, 18);
    writer.text_styled(node.child(4), context.styles.text.body, &shown);
    writer.end();
}

struct RefEntryProps<'a> {
    index: usize,
    entry: &'a GitRefEntry,
    label: &'a str,
    depth: usize,
    is_favorite: bool,
}

/// Emits a Winc branch or tag row: accent checkmark on current branch, amber favorite star,
/// `RefMark` glyph for non-current branches/tags, and optional ahead/behind counts.
fn emit_ref_entry(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: RefEntryProps<'_>,
) {
    let (index, entry, label, depth, is_favorite) =
        (props.index, props.entry, props.label, props.depth, props.is_favorite);
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let data = &context.view.git_log;
    let selected = data.filter.branch.as_deref() == Some(entry.name.as_str());
    writer.begin_container(
        node,
        if selected {
            styles.log_row_selected
        } else {
            styles.log_row
        },
    );
    writer.on_click(context.routes.git_log_select_branch.bind(index as u64));

    let indent_px = 14.0 + depth as f32 * BRANCH_FOLDER_INDENT_PX;
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, indent_px);
    writer.end();

    if entry.is_current && entry.kind != GitRefKind::Tag {
        if is_favorite {
            emit_star_mark(
                writer,
                node.child(2),
                context.styles.shell.frame.fit_row,
                true,
                palette.warning,
            );
        }
        emit_check_mark(
            writer,
            node.child(3),
            context.styles.shell.frame.fit_row,
            palette.accent,
        );
    } else if is_favorite {
        emit_star_mark(
            writer,
            node.child(3),
            context.styles.shell.frame.fit_row,
            true,
            palette.warning,
        );
    } else {
        let mark = match entry.kind {
            GitRefKind::Remote => WincRefMark::Remote,
            GitRefKind::Tag => WincRefMark::Tag,
            _ => WincRefMark::Branch,
        };
        emit_ref_mark(
            writer,
            node.child(3),
            context.styles.shell.frame.fit_row,
            mark,
            palette.text_dim,
        );
    }

    let has_diverge = entry.ahead > 0 || entry.behind > 0;
    let max_cols = if has_diverge { 14 } else { 20 };
    let shown = graph_lanes_ui::truncate_width(label, max_cols);
    let label_style = if selected || entry.is_current {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.text_styled(node.child(4), label_style, &shown);
    if has_diverge {
        spacer(writer, context, node.child(5));
        let diverge = format!("\u{2191}{} \u{2193}{}", entry.ahead, entry.behind);
        writer.text_styled(node.child(6), context.styles.text.dim, &diverge);
    }
    writer.end();
}

/// Renders the branch/column view options popover when `git_options_open` is active.
fn emit_options_popover(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let tree_mode = context.view.git_log.tree_mode;
    writer.container(node, styles.log_options_bar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.fit_row,
            |writer| {
                writer.text_styled(
                    node.child(1).child(1),
                    context.styles.text.title,
                    &tr("git-log-options-title"),
                );
                spacer(writer, context, node.child(1).child(2));
                let close = node.child(1).child(3);
                writer.begin_container(close, styles.log_chip);
                writer.on_click(g3_action(context, G3Command::GitLogToggleOptions));
                writer.text_styled(
                    close.child(1),
                    context.styles.text.muted,
                    &tr("git-commit-close"),
                );
                writer.end();
            },
        );
        writer.text_styled(
            node.child(2),
            context.styles.text.dim,
            &tr("git-log-options-hint"),
        );
        let group = node.child(3);
        let label = if tree_mode {
            tr("git-log-options-tree-on")
        } else {
            tr("git-log-options-tree-flat")
        };
        writer.begin_container(
            group,
            if tree_mode {
                styles.log_chip_active
            } else {
                styles.log_chip
            },
        );
        writer.on_click(g3_action(context, G3Command::GitLogToggleTreeFlat));
        writer.text_styled(
            group.child(1),
            if tree_mode {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            },
            &label,
        );
        writer.end();
        writer.text_styled(
            node.child(4),
            context.styles.text.dim,
            &tr("git-log-options-tags-enabled"),
        );
    });
}

/// Counts flattened refs rows using default unfiltered Winc grouping.
pub(crate) fn refs_row_count(refs: &[GitRefEntry]) -> usize {
    let empty_favs = std::collections::BTreeSet::new();
    let empty_recent = std::collections::VecDeque::new();
    collect_ref_rows_winc(refs, "", 0, &empty_favs, &empty_recent).len()
}

#[derive(Clone, Copy, Debug)]
struct RefsViewportMetrics {
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
    options_open: bool,
}

fn refs_visible_rows_for(metrics: RefsViewportMetrics) -> usize {
    let bottom_height = match metrics.drawer {
        DrawerMode::Hidden => 0.0,
        DrawerMode::Split => split_bottom_height(metrics.viewport_height, metrics.diff_toolbar),
    };
    let options_height = if metrics.options_open { 92.0 } else { 0.0 };
    let available = (bottom_height - LOG_HEADER_HEIGHT_PX - 30.0 - 28.0 - options_height)
        .max(REFS_ROW_PITCH_PX * 3.0);
    (available / REFS_ROW_PITCH_PX).floor().max(3.0) as usize
}

fn refs_visible_rows(context: &RenderContext<'_>) -> usize {
    refs_visible_rows_for(RefsViewportMetrics {
        viewport_height: context.viewport.height.0,
        drawer: context.drawer,
        diff_toolbar: context.diff_toolbar,
        options_open: context.shell.git_options_open,
    })
}

#[cfg(test)]
#[path = "refs_pane/tests.rs"]
mod tests;
