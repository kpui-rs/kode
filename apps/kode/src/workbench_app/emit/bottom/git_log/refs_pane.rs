// @author kongweiguang

//! Compact refs tree for the 3-pane Git Log with live search, groups, and favorites.

use kode_core::i18n::ArgValue;
use kode_git::{GitRefEntry, GitRefKind};
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, g3_action, spacer};
use super::GIT_LOG_COMMIT_ROW_HEIGHT_PX;
use super::graph_lanes_ui;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::REF_ROW_HEIGHT_PX;

/// Refs list pitch: track the shared 24px commit pitch but never dip below the compact ref token
/// so scrollbar math and rendered row heights stay in lockstep after the row height bump.
const REFS_ROW_PITCH_PX: f32 = if GIT_LOG_COMMIT_ROW_HEIGHT_PX > REF_ROW_HEIGHT_PX {
    GIT_LOG_COMMIT_ROW_HEIGHT_PX
} else {
    REF_ROW_HEIGHT_PX
};
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::layout_prefs::GitPaneVisibility;
use crate::workbench_app::messages::G3Command;
use crate::workbench_app::shell_state::{DrawerMode, ListViewport, split_bottom_height};

enum RefRow<'a> {
    Header {
        title_key: &'static str,
        id: u64,
        count: usize,
        kind: GitRefKind,
        collapsed: bool,
    },
    Entry {
        index: usize,
        entry: &'a GitRefEntry,
    },
}

/// Emits the virtualized branch and tag tree with live filter, groups, and favorites.
pub(super) fn emit_refs_pane(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let query = context.shell.w6.git_log_refs_filter.as_str();
    let flat_rows = collect_ref_rows(&data.refs, query, data.collapsed_ref_groups);
    let visible_rows = refs_visible_rows(context);
    let viewport = ListViewport::new(
        context.shell.w6.scroll.git_refs,
        visible_rows,
        0,
        flat_rows.len(),
    );
    let track_px = visible_rows as f32 * REFS_ROW_PITCH_PX;
    writer.begin_container(node, styles.log_refs_pane);
    if let Some(w10) = context.w10 {
        let panes = GitPaneVisibility {
            refs_visible: !context.shell.git_tree_collapsed,
            details_visible: true,
        };
        let width = w10
            .layout_prefs
            .effective_git_refs_width(context.viewport.width.0, panes);
        if let Some(override_layout) = layout_override_fixed_w(width) {
            writer.set_layout_override(override_layout);
        }
    }
    emit_refs_search(writer, context, node.child(1), query);
    if context.shell.git_options_open {
        emit_options_popover(writer, context, node.child(2));
    }
    emit_accessible_ref_count(writer, context, node.child(9), data.refs.len());
    emit_refs_body(
        writer,
        context,
        node.child(3),
        &flat_rows,
        viewport,
        track_px,
    );
    writer.end();
}

/// Emits the virtualized refs list and its proportional scrollbar thumb.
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
            for row in &flat_rows[viewport.visible_range()] {
                match row {
                    RefRow::Header {
                        title_key,
                        id,
                        count,
                        kind,
                        collapsed,
                    } => emit_group_header(
                        writer,
                        context,
                        list.child(*id),
                        title_key,
                        *count,
                        *kind,
                        *collapsed,
                    ),
                    RefRow::Entry { index, entry } => emit_ref_entry(
                        writer,
                        context,
                        list.child(100 + *index as u64),
                        *index,
                        entry,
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

/// Emits the crisp search row at the top of the refs pane using live shell filter state.
fn emit_refs_search(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    query: &str,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_filter_bar, |writer| {
        let input = node.child(1);
        writer.container(input, context.styles.shell.dock.input, |writer| {
            writer.icon(
                input.child(1),
                kpui::prelude::IconId::Search,
                context.styles.text.muted,
            );
            let trimmed = query.trim();
            let placeholder = tr("git-log-refs-search-placeholder");
            let clipped: String = trimmed.chars().take(80).collect();
            let (label, label_style) = if trimmed.is_empty() {
                (placeholder.as_str(), context.styles.text.dim)
            } else {
                (clipped.as_str(), context.styles.text.body)
            };
            writer.text_styled(input.child(2), label_style, label);
        });
    });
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

/// Emits a clickable collapsible group header with chevron, label, and matched count.
fn emit_group_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title_key: &str,
    count: usize,
    kind: GitRefKind,
    collapsed: bool,
) {
    let styles = &context.styles.shell.git_diff;
    let display_title = tr(title_key);
    let label = if kind == GitRefKind::Head {
        display_title
    } else {
        tr_args(
            "git-log-ref-group-count",
            &[
                ("label", ArgValue::Str(&display_title)),
                ("count", ArgValue::Int(count as i64)),
            ],
        )
    };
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
    writer.text_styled(node.child(2), context.styles.text.dim, &label);
    writer.end();
}

/// Collects visible rows in stable HEAD, local, remote, and tag group order.
fn collect_ref_rows<'a>(
    refs: &'a [GitRefEntry],
    query: &str,
    collapsed_mask: u8,
) -> Vec<RefRow<'a>> {
    let needle = query.trim().to_lowercase();
    let groups = [
        (GitRefKind::Head, "git-log-ref-head-current", 10_u64),
        (GitRefKind::Local, "git-log-ref-local", 11_u64),
        (GitRefKind::Remote, "git-log-ref-remote", 12_u64),
        (GitRefKind::Tag, "git-log-ref-tag", 13_u64),
    ];
    let mut rows = Vec::new();
    for (kind, title, id) in groups {
        let matched: Vec<(usize, &GitRefEntry)> = refs
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind == kind && ref_matches(entry, &needle))
            .collect();
        if matched.is_empty() {
            continue;
        }
        let collapsed = collapsed_mask & GitLogController::ref_group_bit(kind) != 0;
        rows.push(RefRow::Header {
            title_key: title,
            id,
            count: matched.len(),
            kind,
            collapsed,
        });
        if !collapsed {
            rows.extend(
                matched
                    .into_iter()
                    .map(|(index, entry)| RefRow::Entry { index, entry }),
            );
        }
    }
    rows
}

/// Case-insensitive substring match across display name and full ref path.
fn ref_matches(entry: &GitRefEntry, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    entry.name.to_lowercase().contains(needle) || entry.full_ref.to_lowercase().contains(needle)
}

/// Emits a filterable ref row with a warm favorite star and checked-out branch accent.
fn emit_ref_entry(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    index: usize,
    entry: &GitRefEntry,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let selected = data.filter.branch.as_deref() == Some(entry.name.as_str())
        || (entry.kind == GitRefKind::Head && data.filter.branch.is_none());
    let style = if selected {
        styles.log_row_selected
    } else {
        styles.log_row
    };
    let favorite = context
        .shell
        .w6
        .branch_prefs
        .favorites
        .contains(&entry.full_ref);
    let has_diverge = entry.ahead > 0 || entry.behind > 0;
    let max_cols = if has_diverge {
        10
    } else if favorite {
        14
    } else {
        15
    };
    let label = graph_lanes_ui::truncate_width(&entry.name, max_cols);
    writer.begin_container(node, style);
    writer.on_click(context.routes.git_log_select_branch.bind(index as u64));
    let icon = if entry.kind == GitRefKind::Tag {
        KodeIcon::Tag.source()
    } else {
        KodeIcon::GitBranch.source()
    };
    writer.icon_source(node.child(1), icon, context.styles.text.muted);
    if favorite {
        writer.text_styled(node.child(4), context.styles.text.warn, "★");
    }
    writer.text_styled(
        node.child(2),
        if entry.is_current {
            context.styles.text.accent
        } else {
            context.styles.text.body
        },
        &label,
    );
    if has_diverge {
        let diverge = format!("+{} -{}", entry.ahead, entry.behind);
        writer.text_styled(node.child(3), context.styles.text.dim, &diverge);
    }
    writer.end();
}

/// Renders the branch-view options popover when `git_options_open` is active.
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

/// Counts flattened refs rows including section headers using default unfiltered state.
pub(crate) fn refs_row_count(refs: &[GitRefEntry]) -> usize {
    collect_ref_rows(refs, "", 0).len()
}

/// Viewport inputs shared by refs emission and mouse-wheel clamping.
#[derive(Clone, Copy, Debug)]
struct RefsViewportMetrics {
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
    options_open: bool,
}

/// Computes visible ref rows from viewport height, drawer mode, and options state.
fn refs_visible_rows_for(metrics: RefsViewportMetrics) -> usize {
    let bottom_height = match metrics.drawer {
        DrawerMode::Hidden => 0.0,
        DrawerMode::Split => split_bottom_height(metrics.viewport_height, metrics.diff_toolbar),
        DrawerMode::FullBody => (metrics.viewport_height - 66.0).max(120.0),
    };
    let options_height = if metrics.options_open { 92.0 } else { 0.0 };
    let available =
        (bottom_height - 32.0 - 30.0 - 28.0 - options_height).max(REFS_ROW_PITCH_PX * 3.0);
    (available / REFS_ROW_PITCH_PX).floor().max(3.0) as usize
}

/// Resolves the refs row budget from the active viewport and options state.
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
