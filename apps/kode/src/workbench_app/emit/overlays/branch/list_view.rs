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
    clamp_branch_popup_scroll, create_branch_fallback_label, emit_branch_submenu,
    emit_submenu_toggle, filter_and_rank_branches,
};
use super::actions_view::emit_separator;
use super::{BRANCH_SCROLLBAR_GUTTER_PX, ScrollbarGutter, apply_list_bounds, apply_row_height};
use crate::workbench_app::chrome::tokens::{BRANCH_ROW_HEIGHT_PX, spacing};

/// Disclosure state for a branch popup section header.
#[derive(Clone, Copy)]
enum RemoteSectionState {
    Fixed,
    Expanded,
    Collapsed,
}

/// One virtualized row in the unified Favorites/Recent/Local/Remote branch list.
enum BranchRow<'a> {
    Header {
        label_key: &'static str,
        remote_state: RemoteSectionState,
    },
    Entry {
        branch: &'a BranchEntry,
        is_local: bool,
    },
}

/// Appends one named section header and its entries when non-empty.
fn push_section<'a>(
    rows: &mut Vec<BranchRow<'a>>,
    label_key: &'static str,
    remote_state: RemoteSectionState,
    entries: Vec<(&'a BranchEntry, bool)>,
) {
    if entries.is_empty() {
        return;
    }
    rows.push(BranchRow::Header {
        label_key,
        remote_state,
    });
    if !matches!(remote_state, RemoteSectionState::Collapsed) {
        for (branch, is_local) in entries {
            rows.push(BranchRow::Entry { branch, is_local });
        }
    }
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
    let find = |full_ref: &str| {
        local
            .iter()
            .chain(remote.iter())
            .find(|branch| branch.full_ref() == full_ref)
    };
    let matches_query = |branch: &BranchEntry| {
        query.is_empty()
            || score_branch_query(branch.name(), query).is_some()
            || score_branch_query(branch.full_ref(), query).is_some()
    };
    let is_local_ref = |full_ref: &str| local.iter().any(|item| item.full_ref() == full_ref);
    let prefs = &context.shell.w6.branch_prefs;
    let favorites: Vec<_> = prefs
        .favorites
        .iter()
        .filter_map(|full_ref| find(full_ref))
        .filter(|branch| matches_query(branch))
        .map(|branch| {
            seen.insert(branch.full_ref().to_owned());
            (branch, is_local_ref(branch.full_ref()))
        })
        .collect();
    push_section(
        &mut rows,
        "git-branch-section-favorites",
        RemoteSectionState::Fixed,
        favorites,
    );
    let recent_refs: Vec<&str> = prefs
        .recent
        .iter()
        .map(String::as_str)
        .filter(|full_ref| !seen.contains(*full_ref))
        .collect();
    let recent: Vec<_> = recent_refs
        .into_iter()
        .filter_map(find)
        .filter(|branch| matches_query(branch))
        .map(|branch| {
            seen.insert(branch.full_ref().to_owned());
            (branch, is_local_ref(branch.full_ref()))
        })
        .collect();
    push_section(
        &mut rows,
        "git-branch-section-recent",
        RemoteSectionState::Fixed,
        recent,
    );
    let local_remaining: Vec<_> = filter_and_rank_branches(local, query)
        .into_iter()
        .filter(|branch| seen.insert(branch.full_ref().to_owned()))
        .map(|branch| (branch, true))
        .collect();
    push_section(
        &mut rows,
        "git-branch-section-local",
        RemoteSectionState::Fixed,
        local_remaining,
    );
    let remote_remaining: Vec<_> = filter_and_rank_branches(remote, query)
        .into_iter()
        .filter(|branch| !seen.contains(branch.full_ref()))
        .map(|branch| (branch, false))
        .collect();
    let remote_state = if query.is_empty() && context.shell.w6.branch_remote_collapsed {
        RemoteSectionState::Collapsed
    } else {
        RemoteSectionState::Expanded
    };
    push_section(
        &mut rows,
        "git-branch-section-remote",
        remote_state,
        remote_remaining,
    );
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
    let multi = &context.shell.w6.git_multi;
    let has_any_repo = !multi.repos.is_empty()
        || !context.view.branches.local().is_empty()
        || !context.view.branches.remote().is_empty()
        || (!context.view.branch.trim().is_empty() && context.view.branch != "No repository");
    if !has_any_repo {
        super::multi_repo::emit_no_repos_empty_state(writer, context, node.child(65_000));
        return;
    }
    if multi.is_multi_repo() {
        super::multi_repo::emit_multi_repo_section(writer, context, node.child(70_000));
    }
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
    if !rows.is_empty() {
        emit_virtual_branch_rows(writer, context, node.child(10), &rows);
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

/// Emits the bounded virtualized branch row window and optional overlay scrollbar.
fn emit_virtual_branch_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    list_node: NodeKey,
    rows: &[BranchRow<'_>],
) {
    let total = rows.len();
    let visible_rows = branch_visible_rows(context.viewport.height.0, context.shell.new_branch_open);
    let offset =
        clamp_branch_popup_scroll(total, visible_rows, context.shell.w6.branch_popup_scroll);
    let window = branch_virtual_slice(total, offset, visible_rows);
    let overflow = total > visible_rows;
    let gutter = if overflow {
        ScrollbarGutter::Visible
    } else {
        ScrollbarGutter::Hidden
    };
    writer.begin_container(list_node, context.styles.shell.controls.project_text);
    apply_list_bounds(
        writer,
        BRANCH_LIST_WIDTH_PX,
        overflow.then(|| branch_list_height(visible_rows)),
    );
    for absolute_index in window {
        let row_key = list_node.child(100 + absolute_index as u64);
        match &rows[absolute_index] {
            BranchRow::Header {
                label_key,
                remote_state,
            } => {
                emit_section_header(
                    writer,
                    context,
                    row_key,
                    &tr(label_key),
                    gutter,
                    *remote_state,
                );
            }
            BranchRow::Entry { branch, is_local } => {
                emit_branch_row(writer, context, row_key, branch, *is_local, gutter);
            }
        }
    }
    if overflow {
        let track_height = branch_list_height(visible_rows);
        if let Some(thumb) = scrollbar::compute_thumb(offset, visible_rows, total, track_height) {
            emit_branch_scrollbar(writer, context, list_node, thumb, track_height);
        }
    }
    writer.end();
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
    remote_state: RemoteSectionState,
) {
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    if !matches!(remote_state, RemoteSectionState::Fixed) {
        writer.on_click(context.routes.extra_w9.branch_toggle_remote.bind(0));
    }
    writer.a11y(SemanticRole::ListItem, label);
    let chevron = if matches!(remote_state, RemoteSectionState::Collapsed) {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    writer.icon_source(row.child(1), chevron.source(), context.styles.text.muted);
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

/// Emits one clean IDEA branch row (`[icon] name  upstream >`) and its optional submenu.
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
    let expanded = context.shell.w6.branch_menu_ref.as_deref() == Some(branch.full_ref());
    let name_style = if branch.occupied_by_other_worktree() {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    let is_fav = context
        .shell
        .w6
        .branch_prefs
        .favorites
        .contains(branch.full_ref());
    let icon_style = if branch.is_current() || is_fav {
        context.styles.text.warn
    } else {
        context.styles.text.muted
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    if !branch.is_current() && !busy {
        writer.on_click(context.routes.checkout_branch.bind(ref_id));
    } else if !busy {
        writer.on_click(context.routes.extra_w9.branch_toggle_menu.bind(ref_id));
    }
    if !busy {
        writer.on_secondary_click(context.routes.extra_w9.branch_toggle_menu.bind(ref_id));
    }
    writer.a11y(SemanticRole::ListItem, branch.name());
    let has_sync = branch.ahead() > 0 || branch.behind() > 0;
    let sync_label = has_sync.then(|| format!("↑{} ↓{}", branch.ahead(), branch.behind()));
    let has_worktree = branch.occupied_by_other_worktree();
    let max_name_chars = branch_name_max_chars(BranchRowBudget {
        upstream: branch.upstream(),
        sync_label: sync_label.as_deref(),
        has_worktree,
        show_submenu_chevron: !busy,
        has_scrollbar_gutter: matches!(gutter, ScrollbarGutter::Visible),
    });
    let display_name = truncate_branch_name(branch.name(), max_name_chars);
    let marker = if branch.is_current() {
        KodeIcon::Tag
    } else {
        KodeIcon::GitBranch
    };
    writer.icon_source(row.child(1), marker.source(), icon_style);
    writer.text_styled(row.child(2), name_style, &display_name);
    spacer(writer, context, row.child(3));
    if let Some(upstream) = branch.upstream() {
        writer.text_styled(row.child(4), context.styles.text.dim, upstream);
    }
    if let Some(sync) = sync_label.as_deref() {
        writer.text_styled(row.child(5), context.styles.text.muted, sync);
    }
    if has_worktree {
        writer.text_static(row.child(6), context.styles.text.warn, "WT");
    }
    if !busy {
        emit_submenu_toggle(writer, context, row, branch, ref_id, expanded);
    }
    emit_scrollbar_gutter(writer, context, row, gutter);
    writer.end();
    if expanded && !busy {
        emit_branch_submenu(
            writer,
            context,
            row.child(900),
            branch,
            is_local,
            ref_id,
        );
    }
}

/// Row trailing content descriptors used to compute available branch-name width.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BranchRowBudget<'a> {
    pub(crate) upstream: Option<&'a str>,
    pub(crate) sync_label: Option<&'a str>,
    pub(crate) has_worktree: bool,
    pub(crate) show_submenu_chevron: bool,
    pub(crate) has_scrollbar_gutter: bool,
}

/// Computes how many characters fit in the branch name column from live row width.
///
/// Reserves width only for trailing badges and the clean `>` submenu chevron,
/// matching the `menu_item` 10px horizontal padding and 8px sibling gap.
pub(crate) fn branch_name_max_chars(budget: BranchRowBudget<'_>) -> usize {
    let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    let has_trailing = budget.upstream.is_some()
        || budget.sync_label.is_some()
        || budget.has_worktree
        || budget.show_submenu_chevron;
    let mut used_px = if has_trailing { 52.0 } else { 44.0 };
    if budget.has_scrollbar_gutter {
        used_px += BRANCH_SCROLLBAR_GUTTER_PX;
    }
    if budget.show_submenu_chevron {
        // Single compact 22px `>` submenu chevron button.
        used_px += 26.0;
    }
    if let Some(up) = budget.upstream {
        used_px += crate::workbench_app::font_metrics::text_width_px(up, font_px).min(96.0) + 8.0;
    }
    if let Some(sync) = budget.sync_label {
        used_px += crate::workbench_app::font_metrics::text_width_px(sync, font_px) + 8.0;
    }
    if budget.has_worktree {
        used_px += 26.0;
    }
    let avail_px = (BRANCH_LIST_WIDTH_PX - used_px).max(60.0);
    let char_px = crate::workbench_app::font_metrics::ui_char_width_px(font_px, true).max(1.0);
    (avail_px / char_px).floor().clamp(12.0, 44.0) as usize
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
