// @author kongweiguang

//! Compact refs tree for the 3-pane Git Log.

use kode_core::i18n::ArgValue;
use kode_git::{GitRefEntry, GitRefKind};
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, g3_action, spacer};
use super::graph_lanes_ui;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::REF_ROW_HEIGHT_PX;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::layout_prefs::GitPaneVisibility;
use crate::workbench_app::messages::G3Command;
use crate::workbench_app::shell_state::{DrawerMode, ListViewport, split_bottom_height};

enum RefRow<'a> {
    Header(&'static str, u64, usize, GitRefKind),
    Entry(usize, &'a GitRefEntry),
}

/// Emits the virtualized branch and tag tree with active-filter highlighting.
pub(super) fn emit_refs_pane(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let flat_rows = collect_ref_rows(&data.refs);
    let visible_rows = refs_visible_rows(context);
    let viewport = ListViewport::new(
        context.shell.w6.scroll.git_refs,
        visible_rows,
        0,
        flat_rows.len(),
    );
    let track_px = visible_rows as f32 * REF_ROW_HEIGHT_PX;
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
    let heading = tr_args(
        "git-log-refs-heading",
        &[("count", ArgValue::Int(data.refs.len() as i64))],
    );
    writer.text_styled(node.child(1), context.styles.text.dim, &heading);
    if context.shell.git_options_open {
        emit_options_popover(writer, context, node.child(2));
    }
    let body = node.child(3);
    writer.container(body, styles.diff_body_row, |writer| {
        let list = body.child(1);
        writer.container(list, styles.log_center_pane, |writer| {
            for row in &flat_rows[viewport.visible_range()] {
                match row {
                    RefRow::Header(title_key, id, count, kind) => {
                        emit_group_header(
                            writer,
                            context,
                            list.child(*id),
                            title_key,
                            *count,
                            *kind,
                        );
                    }
                    RefRow::Entry(index, entry) => {
                        emit_ref_entry(
                            writer,
                            context,
                            list.child(100 + *index as u64),
                            *index,
                            entry,
                        );
                    }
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
    writer.end();
}

/// Emits a muted group label, category icon, and localized reference count.
fn emit_group_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title_key: &str,
    count: usize,
    kind: GitRefKind,
) {
    let styles = &context.styles.shell.git_diff;
    let display_title = tr(title_key);
    let label = tr_args(
        "git-log-ref-group-count",
        &[
            ("label", ArgValue::Str(&display_title)),
            ("count", ArgValue::Int(count as i64)),
        ],
    );
    let icon = match kind {
        GitRefKind::Head => KodeIcon::Locate.source(),
        GitRefKind::Tag => KodeIcon::Tag.source(),
        GitRefKind::Local | GitRefKind::Remote => KodeIcon::GitBranch.source(),
    };
    writer.begin_container(node, styles.log_group_header);
    writer.icon_source(node.child(1), icon, context.styles.text.dim);
    writer.text_styled(node.child(2), context.styles.text.dim, &label);
    writer.end();
}

/// Collects visible rows in stable HEAD, local, remote, and tag group order.
fn collect_ref_rows(refs: &[GitRefEntry]) -> Vec<RefRow<'_>> {
    let groups = [
        (GitRefKind::Head, "git-log-ref-head-current", 10_u64),
        (GitRefKind::Local, "git-log-ref-local", 11_u64),
        (GitRefKind::Remote, "git-log-ref-remote", 12_u64),
        (GitRefKind::Tag, "git-log-ref-tag", 13_u64),
    ];
    let mut rows = Vec::new();
    for (kind, title, id) in groups {
        let count = refs.iter().filter(|entry| entry.kind == kind).count();
        if count == 0 {
            continue;
        }
        rows.push(RefRow::Header(title, id, count, kind));
        rows.extend(
            refs.iter()
                .enumerate()
                .filter(|(_, entry)| entry.kind == kind)
                .map(|(index, entry)| RefRow::Entry(index, entry)),
        );
    }
    rows
}

/// Emits a filterable ref row and accentuates the checked-out branch.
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
    let has_diverge = entry.ahead > 0 || entry.behind > 0;
    let max_cols = if has_diverge { 10 } else { 15 };
    let label = graph_lanes_ui::truncate_width(&entry.name, max_cols);
    writer.begin_container(node, style);
    writer.on_click(context.routes.git_log_select_branch.bind(index as u64));
    let icon = if entry.kind == GitRefKind::Tag {
        KodeIcon::Tag.source()
    } else {
        KodeIcon::GitBranch.source()
    };
    writer.icon_source(node.child(1), icon, context.styles.text.muted);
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

/// Counts flattened refs rows including section headers.
pub(crate) fn refs_row_count(refs: &[GitRefEntry]) -> usize {
    collect_ref_rows(refs).len()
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
    let available = (bottom_height - 32.0 - 28.0 - options_height).max(REF_ROW_HEIGHT_PX * 3.0);
    (available / REF_ROW_HEIGHT_PX).floor().max(3.0) as usize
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
