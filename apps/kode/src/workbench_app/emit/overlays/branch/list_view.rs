// @author kongweiguang

//! Virtualized branch rows grouped into Favorites, Recent, Local, and Remote sections.

use std::collections::BTreeSet;

use kode_core::i18n::ArgValue;
use kode_git::{BranchEntry, score_branch_query};
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::spacer;
use crate::workbench_app::i18n::{tr, tr_args};

use super::super::super::common::RenderContext;
use super::super::super::scrollbar::{self, ScrollbarThumb};
use super::super::branch_actions::{
    BRANCH_LIST_WIDTH_PX, branch_list_height, branch_virtual_slice, branch_visible_rows,
    clamp_branch_popup_scroll, create_branch_fallback_label, emit_local_branch_ops,
    filter_and_rank_branches,
};
use super::actions_view::emit_separator;
use super::{BRANCH_SCROLLBAR_GUTTER_PX, ScrollbarGutter, apply_list_bounds, apply_row_height};
use crate::workbench_app::chrome::tokens::{BRANCH_ROW_HEIGHT_PX, spacing};

/// One virtualized row in the unified Favorites/Recent/Local/Remote branch list.
enum BranchRow<'a> {
    Header(&'static str),
    Entry {
        branch: &'a BranchEntry,
        is_local: bool,
    },
}

/// Builds grouped virtual rows with search matching across every section.
fn build_branch_rows<'a>(
    context: &RenderContext<'_>,
    query: &str,
    local: &'a [BranchEntry],
    remote: &'a [BranchEntry],
) -> Vec<BranchRow<'a>> {
    let mut rows = Vec::with_capacity(local.len() + remote.len() + 6);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let find = |full_ref: &str| -> Option<&'a BranchEntry> {
        local
            .iter()
            .chain(remote.iter())
            .find(|branch| branch.full_ref() == full_ref)
    };
    let matches_query = |branch: &BranchEntry| -> bool {
        query.is_empty()
            || score_branch_query(branch.name(), query).is_some()
            || score_branch_query(branch.full_ref(), query).is_some()
    };
    let prefs = &context.shell.w6.branch_prefs;
    let favorites: Vec<&BranchEntry> = prefs
        .favorites
        .iter()
        .filter_map(|full_ref| find(full_ref))
        .filter(|branch| matches_query(branch))
        .collect();
    if !favorites.is_empty() {
        rows.push(BranchRow::Header("git-branch-section-favorites"));
        for branch in favorites {
            seen.insert(branch.full_ref().to_owned());
            let is_local = local
                .iter()
                .any(|item| item.full_ref() == branch.full_ref());
            rows.push(BranchRow::Entry { branch, is_local });
        }
    }
    let recent: Vec<&BranchEntry> = prefs
        .recent
        .iter()
        .filter(|full_ref| !seen.contains(*full_ref))
        .filter_map(|full_ref| find(full_ref))
        .filter(|branch| matches_query(branch))
        .collect();
    if !recent.is_empty() {
        rows.push(BranchRow::Header("git-branch-section-recent"));
        for branch in recent {
            seen.insert(branch.full_ref().to_owned());
            let is_local = local
                .iter()
                .any(|item| item.full_ref() == branch.full_ref());
            rows.push(BranchRow::Entry { branch, is_local });
        }
    }
    let local_remaining: Vec<&BranchEntry> = filter_and_rank_branches(local, query)
        .into_iter()
        .filter(|branch| !seen.contains(branch.full_ref()))
        .collect();
    if !local_remaining.is_empty() {
        rows.push(BranchRow::Header("git-branch-section-local"));
        for branch in local_remaining {
            seen.insert(branch.full_ref().to_owned());
            rows.push(BranchRow::Entry {
                branch,
                is_local: true,
            });
        }
    }
    let remote_remaining: Vec<&BranchEntry> = filter_and_rank_branches(remote, query)
        .into_iter()
        .filter(|branch| !seen.contains(branch.full_ref()))
        .collect();
    if !remote_remaining.is_empty() {
        rows.push(BranchRow::Header("git-branch-section-remote"));
        for branch in remote_remaining {
            rows.push(BranchRow::Entry {
                branch,
                is_local: false,
            });
        }
    }
    rows
}

/// Emits the grouped virtualized branch list with fallback creation and detached label.
pub(super) fn emit_branch_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let _legacy_pager_route = context.routes.extra_w9.branch_scroll_page;
    let query = context.shell.branch_filter.trim();
    if let Some(oid) = context.view.branches.detached_head_oid() {
        let label = format_detached_head(oid.as_str());
        writer.text_styled(node.child(5), context.styles.text.accent, &label);
    }
    let rows = build_branch_rows(
        context,
        query,
        context.view.branches.local(),
        context.view.branches.remote(),
    );
    if !rows.is_empty() {
        emit_separator(writer, context, node.child(0));
    }
    let fallback = create_branch_fallback_label(
        context.view.branches.local(),
        context.view.branches.remote(),
        query,
    );
    let total = rows.len();
    if total > 0 {
        let visible_rows =
            branch_visible_rows(context.viewport.height.0, context.shell.new_branch_open);
        let offset =
            clamp_branch_popup_scroll(total, visible_rows, context.shell.w6.branch_popup_scroll);
        let window = branch_virtual_slice(total, offset, visible_rows);
        let overflow = total > visible_rows;
        let gutter = if overflow {
            ScrollbarGutter::Visible
        } else {
            ScrollbarGutter::Hidden
        };
        let list_node = node.child(10);
        writer.begin_container(list_node, context.styles.shell.controls.project_text);
        apply_list_bounds(
            writer,
            BRANCH_LIST_WIDTH_PX,
            overflow.then(|| branch_list_height(visible_rows)),
        );
        for absolute_index in window {
            let row_key = list_node.child(100 + absolute_index as u64);
            match &rows[absolute_index] {
                BranchRow::Header(label_key) => {
                    emit_section_header(writer, context, row_key, &tr(label_key), gutter);
                }
                BranchRow::Entry { branch, is_local } => {
                    emit_branch_row(writer, context, row_key, branch, *is_local, gutter);
                }
            }
        }
        if overflow {
            let track_height = branch_list_height(visible_rows);
            if let Some(thumb) = scrollbar::compute_thumb(offset, visible_rows, total, track_height)
            {
                emit_branch_scrollbar(writer, context, list_node, thumb, track_height);
            }
        }
        writer.end();
    }
    if let Some(fallback) = fallback {
        let fb_node = node.child(50_000);
        writer.begin_container(fb_node, context.styles.shell.controls.menu_item);
        writer.on_click(command_action_toggle_new_branch(context));
        writer.icon_source(
            fb_node.child(1),
            KodeIcon::Plus.source(),
            context.styles.text.accent,
        );
        writer.text_styled(fb_node.child(2), context.styles.text.accent, &fallback);
        writer.end();
    } else if rows.is_empty() {
        let empty = tr("git-branch-empty");
        writer.text_styled(node.child(60_000), context.styles.text.dim, &empty);
    }
}

/// Emits the slim proportional overlay scrollbar anchored to the branch list right edge.
fn emit_branch_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    list_node: NodeKey,
    thumb: ScrollbarThumb,
    track_height_px: f32,
) {
    let track_x = (BRANCH_LIST_WIDTH_PX - scrollbar::SCROLLBAR_TRACK_WIDTH_PX).max(0.0);
    scrollbar::emit_overlay_scrollbar(
        writer,
        &context.styles.scrollbar,
        list_node.child(900_000),
        thumb,
        track_x,
        track_height_px,
    );
}

/// Emits one IDEA section header row with a disclosure chevron and muted label.
fn emit_section_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    label: &str,
    gutter: ScrollbarGutter,
) {
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    writer.a11y(SemanticRole::ListItem, label);
    writer.icon_source(
        row.child(1),
        KodeIcon::ChevronDown.source(),
        context.styles.text.muted,
    );
    writer.text_styled(row.child(2), context.styles.text.dim, label);
    emit_scrollbar_gutter(writer, context, row, gutter);
    writer.end();
}

/// Reserves a 10px right gutter beside the 6px overlay scrollbar thumb when overflowing.
fn emit_scrollbar_gutter(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    gutter: ScrollbarGutter,
) {
    if matches!(gutter, ScrollbarGutter::Hidden) {
        return;
    }
    let trailing_w = (BRANCH_SCROLLBAR_GUTTER_PX - spacing().s8().0).max(0.0);
    writer.begin_container(row.child(30), context.styles.shell.frame.spacer);
    if let Ok(over) =
        LayoutOverride::new_checked(trailing_w, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(over);
    }
    writer.end();
}

/// Emits one branch row with current/upstream/sync/worktree markers and local actions.
fn emit_branch_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    is_local: bool,
    gutter: ScrollbarGutter,
) {
    let ref_id = context.intern(branch.full_ref());
    let busy = context.shell.branch_flow.is_busy();
    let name_style = if branch.is_current() {
        context.styles.text.accent
    } else if branch.occupied_by_other_worktree() {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    if !branch.is_current() && !busy {
        writer.on_click(context.routes.checkout_branch.bind(ref_id));
    }
    writer.a11y(SemanticRole::ListItem, branch.name());
    let has_sync = branch.ahead() > 0 || branch.behind() > 0;
    let has_upstream = branch.upstream().is_some();
    let has_worktree = branch.occupied_by_other_worktree();
    let show_local_ops = is_local && !branch.is_current() && !has_worktree && !busy;
    let max_name_chars = if show_local_ops || (has_sync && has_worktree) {
        14
    } else if has_sync || has_upstream || has_worktree {
        20
    } else {
        30
    };
    let display_name = truncate_branch_name(branch.name(), max_name_chars);
    let marker = if branch.is_current() {
        KodeIcon::Tag
    } else {
        KodeIcon::GitBranch
    };
    writer.icon_source(row.child(1), marker.source(), name_style);
    writer.text_styled(row.child(2), name_style, &display_name);
    if has_upstream || has_sync || has_worktree || show_local_ops {
        spacer(writer, context, row.child(3));
    }
    if let Some(upstream) = branch.upstream() {
        writer.text_styled(row.child(4), context.styles.text.dim, upstream);
    }
    if has_sync {
        let sync = format!("↑{} ↓{}", branch.ahead(), branch.behind());
        writer.text_styled(row.child(5), context.styles.text.muted, &sync);
    }
    if has_worktree {
        writer.text_static(row.child(6), context.styles.text.warn, "WT");
    }
    if show_local_ops {
        emit_local_branch_ops(writer, context, row, branch, ref_id);
    }
    emit_scrollbar_gutter(writer, context, row, gutter);
    writer.end();
}

/// Formats a detached `HEAD` label via Fluent with a 7-character short OID.
pub(crate) fn format_detached_head(oid: &str) -> String {
    let short = oid.get(..7).unwrap_or(oid);
    tr_args("git-branch-detached-at", &[("short", ArgValue::Str(short))])
}

/// Truncates a long branch name cleanly at Unicode character boundaries.
pub(crate) fn truncate_branch_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

/// Binds the create-branch fallback row to toggle the inline form (or Noop while busy).
fn command_action_toggle_new_branch(context: &RenderContext<'_>) -> kpui::prelude::BoundAction {
    if context.shell.branch_flow.is_busy() {
        crate::workbench_app::emit::common::command_action(
            context,
            crate::workbench_app::messages::Command::Noop,
        )
    } else {
        crate::workbench_app::emit::common::command_action(
            context,
            crate::workbench_app::messages::Command::ToggleNewBranchInput,
        )
    }
}
