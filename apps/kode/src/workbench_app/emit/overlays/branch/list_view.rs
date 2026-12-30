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
    BRANCH_LIST_WIDTH_PX, BRANCH_POPUP_ROW_HEIGHT_PX, branch_list_height, branch_virtual_slice,
    branch_visible_rows, clamp_branch_popup_scroll, create_branch_fallback_label,
    emit_branch_submenu, emit_submenu_toggle, filter_and_rank_branches,
};
use super::actions_view::emit_separator;
use super::widgets::{
    apply_fixed_size, branch_name_max_chars, emit_amber_tag_icon, emit_fixed_spacer,
    format_ahead_behind, format_detached_head, truncate_branch_name, BranchRowBudget,
};
use super::{BRANCH_SCROLLBAR_GUTTER_PX, ScrollbarGutter, apply_list_bounds, apply_row_height};
use crate::workbench_app::chrome::tokens::spacing;

/// Horizontal indent (`20px`) applied to branch rows beneath section headers.
pub(super) const BRANCH_ROW_INDENT_PX: f32 = 20.0;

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

/// Resolves the localized section header label, using `Local Branches in <repo>` for local refs.
fn section_header_label(context: &RenderContext<'_>, label_key: &str) -> String {
    if label_key == "git-branch-section-local" {
        let repo_name = context
            .shell
            .w6
            .git_multi
            .active_repo()
            .map(|r| r.name.as_str())
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                std::path::Path::new(context.workspace_root)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|name| !name.trim().is_empty())
            });
        if let Some(repo) = repo_name {
            return tr_args("git-branch-local-in-repo", &[("repo", ArgValue::Str(repo))]);
        }
    }
    tr(label_key)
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
        let fb_selected = super::super::branch_actions::nav::is_selected(
            context.shell,
            &context.view.branches,
            &context.view.branch,
            &super::super::branch_actions::nav::NavTarget::CreateFallback(query.to_owned()),
        );
        let fb_style = if fb_selected {
            context.styles.shell.dock.tree_row_selected
        } else {
            context.styles.shell.controls.menu_item
        };
        writer.begin_container(fb_node, fb_style);
        writer.on_click(command_action_toggle_new_branch(context));
        let fb_fg = if fb_selected {
            context.styles.text.body
        } else {
            context.styles.text.accent
        };
        writer.icon_source(fb_node.child(1), KodeIcon::Plus.source(), fb_fg);
        writer.text_styled(fb_node.child(2), fb_fg, &fallback);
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
                    &section_header_label(context, label_key),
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

/// Emits one `26px` section header row with a disclosure chevron and muted label.
fn emit_section_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    label: &str,
    gutter: ScrollbarGutter,
    remote_state: RemoteSectionState,
) {
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_POPUP_ROW_HEIGHT_PX);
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
    apply_fixed_size(writer, 13.0, 13.0);
    writer.text_styled(row.child(2), context.styles.text.muted, label);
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

/// Selects highlighted or default menu-item styling for one branch row.
fn branch_row_style(context: &RenderContext<'_>, full_ref: &str, is_local: bool) -> kpui::prelude::StyleId {
    let target = super::super::branch_actions::nav::NavTarget::BranchEntry {
        full_ref: full_ref.to_owned(),
        is_local,
    };
    if super::super::branch_actions::nav::is_selected(context.shell, &context.view.branches, &context.view.branch, &target) {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.controls.menu_item
    }
}

/// Emits one clean branch row (`[icon] name  upstream >`) and its optional submenu.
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
    writer.begin_container(row, branch_row_style(context, branch.full_ref(), is_local));
    apply_row_height(writer, BRANCH_POPUP_ROW_HEIGHT_PX);
    if !busy {
        writer.on_click(context.routes.extra_w9.branch_toggle_menu.bind(ref_id));
        writer.on_secondary_click(context.routes.extra_w9.branch_toggle_menu.bind(ref_id));
    }
    writer.a11y(SemanticRole::ListItem, branch.name());
    let sync_label = format_ahead_behind(branch.ahead(), branch.behind());
    let has_worktree = branch.occupied_by_other_worktree();
    let max_name_chars = branch_name_max_chars(BranchRowBudget {
        upstream: branch.upstream(),
        sync_label: sync_label.as_deref(),
        has_worktree,
        show_submenu_chevron: !busy,
        has_scrollbar_gutter: matches!(gutter, ScrollbarGutter::Visible),
    });
    let display_name = truncate_branch_name(branch.name(), max_name_chars);
    emit_fixed_spacer(writer, context, row.child(19), BRANCH_ROW_INDENT_PX);
    if branch.is_current() {
        emit_amber_tag_icon(writer, context, row.child(1));
    } else {
        writer.icon_source(row.child(1), KodeIcon::GitBranch.source(), icon_style);
        apply_fixed_size(writer, 14.0, 14.0);
    }
    writer.text_styled(row.child(2), name_style, &display_name);
    if branch.is_current() {
        writer.icon_source(
            row.child(7),
            KodeIcon::Check.source(),
            context.styles.text.warn,
        );
        apply_fixed_size(writer, 12.0, 12.0);
    }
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
