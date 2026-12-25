// @author kongweiguang

//! Topbar Branch Picker Popover (`260..420px`, unlimited virtualized list, fuzzy ranking,
//! `Alt` -> `Pull --rebase`, 5 quick actions, `Create branch "<query>"` fallback, and badges).

use kode_git::{BranchEntry, score_branch_query};
use kpui::prelude::{IconId, NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, spacer, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use kode_core::i18n::ArgValue;

/// Minimum width of the unified topbar Branch Picker Popover (px).
#[allow(dead_code, reason = "Canonical popover layout metric shared with popup frame styling")]
pub(crate) const BRANCH_PICKER_MIN_WIDTH_PX: f32 = 260.0;
/// Maximum width of the unified topbar Branch Picker Popover (px).
#[allow(dead_code, reason = "Canonical popover layout metric shared with popup frame styling")]
pub(crate) const BRANCH_PICKER_MAX_WIDTH_PX: f32 = 420.0;
/// Maximum height of the unified topbar Branch Picker Popover (px).
pub(crate) const BRANCH_PICKER_MAX_HEIGHT_PX: f32 = 520.0;
/// Rounded radius matching `RADIUS_ISLAND` (px).
#[allow(dead_code, reason = "Canonical popover layout metric shared with popup frame styling")]
pub(crate) const BRANCH_PICKER_RADIUS_PX: f32 = 10.0;
/// Single branch row height (px).
pub(crate) const BRANCH_ROW_HEIGHT_PX: f32 = 24.0;

/// Returns the label of the primary pull action (`Pull --rebase` while `Alt` is held).
#[cfg(test)]
#[must_use]
pub(crate) const fn pull_action_label(alt_held: bool) -> &'static str {
    if alt_held {
        "Pull --rebase"
    } else {
        "Pull"
    }
}

/// Ranks `(name, full_ref)` pairs with contiguous-substring-first fuzzy scoring (zero fixed cap).
#[must_use]
pub(crate) fn rank_branch_ref_indices(entries: &[(&str, &str)], query: &str) -> Vec<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return (0..entries.len()).collect();
    }
    let mut scored: Vec<(i32, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, (name, full_ref))| {
            let score = score_branch_query(name, trimmed)
                .or_else(|| score_branch_query(full_ref, trimmed))?;
            Some((score, idx))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, idx)| idx).collect()
}

/// Filters and ranks branches with contiguous-substring-first fuzzy scoring (zero fixed cap).
#[must_use]
pub(crate) fn filter_and_rank_branches<'a>(
    entries: &'a [BranchEntry],
    query: &str,
) -> Vec<&'a BranchEntry> {
    let refs: Vec<(&str, &str)> = entries
        .iter()
        .map(|b| (b.name(), b.full_ref()))
        .collect();
    rank_branch_ref_indices(&refs, query)
        .into_iter()
        .filter_map(|idx| entries.get(idx))
        .collect()
}

/// Returns `Some(label)` when the picker should show `Create branch "<query>"` fallback.
#[must_use]
pub(crate) fn create_branch_fallback_label_for_names(
    names: &[&str],
    query: &str,
) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let exact = names.iter().any(|name| name.eq_ignore_ascii_case(trimmed));
    (!exact).then(|| tr_args("git-branch-create-fallback", &[("branch", ArgValue::Str(trimmed))]))
}

/// Returns `Some(label)` when the picker should show `Create branch "<query>"` fallback.
#[must_use]
pub(crate) fn create_branch_fallback_label(
    local: &[BranchEntry],
    remote: &[BranchEntry],
    query: &str,
) -> Option<String> {
    let names: Vec<&str> = local
        .iter()
        .chain(remote.iter())
        .map(BranchEntry::name)
        .collect();
    create_branch_fallback_label_for_names(&names, query)
}

/// Returns a bounded virtual viewport slice `[start..end)` over an arbitrary-length branch list.
#[must_use]
pub(crate) fn branch_virtual_slice(
    total: usize,
    scroll_offset: usize,
    visible_rows: usize,
) -> std::ops::Range<usize> {
    let start = scroll_offset.min(total);
    let end = start.saturating_add(visible_rows.max(1)).min(total);
    start..end
}

/// Emits the complete interactive Branch popup inside the shared popup menu surface.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    emit_header(writer, context, menu.child(1));
    emit_filter_input(writer, context, menu.child(2));
    emit_quick_actions(writer, context, menu.child(3));
    emit_new_branch_section(writer, context, menu.child(20));
    emit_branch_list(writer, context, menu.child(40));
}

/// Emits the active branch / detached `HEAD` and ongoing op-state header.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let branches = &context.view.branches;
    let title = if let Some(current) = branches.current_branch() {
        current.to_owned()
    } else if let Some(oid) = branches.detached_head_oid() {
        format_detached_head(oid.as_str())
    } else {
        context.view.branch.clone()
    };
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &title);
        if !context.view.repo_op_state.is_normal() {
            let op_label = context.view.repo_op_state.label();
            writer.text_static(node.child(2), context.styles.text.warn, op_label);
        }
    });
}

/// Emits the clickable branch filter input box.
fn emit_filter_input(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let a11y_lbl = tr("git-branch-filter-a11y");
    let placeholder = tr("git-branch-filter-placeholder");
    writer.begin_container(node, context.styles.shell.dock.input);
    writer.on_click(command_action(context, Command::FocusBranchFilter));
    writer.a11y(SemanticRole::TextBox, &a11y_lbl);
    writer.icon(node.child(1), IconId::Search, context.styles.text.muted);
    if context.shell.branch_filter.is_empty() {
        writer.text_styled(node.child(2), context.styles.text.dim, &placeholder);
    } else {
        writer.text_styled(node.child(2), context.styles.text.body, &context.shell.branch_filter);
    }
    writer.end();
}

/// Emits the 5 top quick actions localized via Fluent.
fn emit_quick_actions(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let pull_label = if context.shell.w6.branch_alt_held {
        tr("git-branch-pull-rebase")
    } else {
        tr("git-branch-pull")
    };
    let actions = [
        (KodeIcon::GitPull.source(), pull_label, "Ctrl+T", Some(command_action(context, Command::UpdateProject))),
        (KodeIcon::GitPush.source(), tr("git-branch-push"), "Ctrl+Shift+K", Some(command_action(context, Command::PushCurrentBranch))),
        (KodeIcon::Refresh.source(), tr("git-branch-fetch"), "", Some(command_action(context, Command::UpdateProject))),
        (KodeIcon::Plus.source(), tr("git-branch-new"), "", Some(command_action(context, Command::ToggleNewBranchInput))),
        (KodeIcon::Folder.source(), tr("git-branch-new-worktree"), "", Some(context.routes.extra_w9.branch_worktrees.bind(0))),
    ];
    for (index, (icon, label, shortcut, bound_opt)) in actions.into_iter().enumerate() {
        let row = node.child(index as u64);
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        if let Some(bound) = bound_opt {
            writer.on_click(bound);
        }
        writer.a11y(SemanticRole::MenuItem, &label);
        writer.icon_source(row.child(1), icon, context.styles.text.muted);
        writer.text_styled(row.child(2), context.styles.text.body, &label);
        if !shortcut.is_empty() {
            spacer(writer, context, row.child(3));
            writer.text_static(row.child(4), context.styles.text.dim, shortcut);
        }
        writer.end();
    }
}

/// Emits the inline new-branch creation form when expanded (no duplicate trigger row).
fn emit_new_branch_section(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    if !context.shell.new_branch_open {
        return;
    }
    let form = node.child(2);
    let placeholder = tr("git-branch-name-placeholder");
    let checkout_lbl = tr("git-branch-checkout-after");
    let create_lbl = tr("git-branch-create");
    let cancel_lbl = tr("git-commit-cancel");
    writer.container(form, context.styles.shell.dock.commit_footer, |writer| {
        if let Some((_, short_oid)) = context.shell.w6.pending_branch_base.as_ref() {
            let base_label = tr_args("git-branch-base-commit", &[("short", ArgValue::Str(short_oid))]);
            writer.text_styled(form.child(10), context.styles.text.accent, &base_label);
        }
        writer.begin_container(form.child(1), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::Noop));
        if context.shell.new_branch_name.is_empty() {
            writer.text_styled(form.child(2), context.styles.text.dim, &placeholder);
        } else {
            writer.text_styled(form.child(2), context.styles.text.body, &context.shell.new_branch_name);
        }
        writer.end();

        writer.begin_container(form.child(3), context.styles.shell.frame.topbar_group);
        writer.on_click(command_action(context, Command::ToggleNewBranchCheckout));
        writer.a11y(SemanticRole::CheckBox, &checkout_lbl);
        let glyph = if context.shell.new_branch_checkout { "☑" } else { "☐" };
        writer.text_static(form.child(4), context.styles.text.accent, glyph);
        writer.text_styled(form.child(5), context.styles.text.body, &checkout_lbl);
        writer.end();

        if let Some(error) = &context.shell.new_branch_error {
            writer.text_styled(form.child(6), context.styles.text.error, error);
        }

        writer.container(form.child(7), context.styles.shell.frame.fit_row, |writer| {
            text_button(writer, form.child(8), context.styles.shell.controls.button_for(&create_lbl, true), &create_lbl, context.styles.text.white, command_action(context, Command::ConfirmNewBranch));
            text_button(writer, form.child(9), context.styles.shell.controls.button_for(&cancel_lbl, false), &cancel_lbl, context.styles.text.body, command_action(context, Command::CancelNewBranch));
        });
    });
}

/// Emits fuzzy-ranked, grouped (`Favorites`/`Recent`/`Local`/`Remote`), virtually scrollable branches.
fn emit_branch_list(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let query = context.shell.branch_filter.trim();
    let prefs = &context.shell.w6.branch_prefs;
    let local = filter_and_rank_branches(context.view.branches.local(), query);
    let remote = filter_and_rank_branches(context.view.branches.remote(), query);
    let max_visible =
        ((BRANCH_PICKER_MAX_HEIGHT_PX / BRANCH_ROW_HEIGHT_PX).floor() as usize).max(1);
    let scroll_offset = context.shell.w6.branch_scroll_offset;

    let favorites: Vec<&BranchEntry> = local
        .iter()
        .chain(remote.iter())
        .copied()
        .filter(|b| prefs.classify_group(b.full_ref(), kode_git::BranchGroup::Local) == kode_git::BranchGroup::Favorites)
        .collect();
    let recent: Vec<&BranchEntry> = local
        .iter()
        .chain(remote.iter())
        .copied()
        .filter(|b| prefs.classify_group(b.full_ref(), kode_git::BranchGroup::Local) == kode_git::BranchGroup::Recent)
        .collect();

    if !favorites.is_empty() {
        let lbl = tr("git-branch-section-favorites");
        writer.text_styled(node.child(2), context.styles.text.dim, &lbl);
        for (index, branch) in favorites.iter().enumerate() {
            emit_branch_row(writer, context, node.child(20_000 + index as u64), branch, !branch.is_remote());
        }
    }
    if !recent.is_empty() {
        let lbl = tr("git-branch-section-recent");
        writer.text_styled(node.child(3), context.styles.text.dim, &lbl);
        for (index, branch) in recent.iter().enumerate() {
            emit_branch_row(writer, context, node.child(30_000 + index as u64), branch, !branch.is_remote());
        }
    }
    let total_local = local.len();
    let clamped_offset = scroll_offset.min(total_local.saturating_sub(max_visible));
    if !local.is_empty() {
        let lbl = tr("git-branch-section-local");
        writer.text_styled(node.child(1), context.styles.text.dim, &lbl);
        let slice = branch_virtual_slice(total_local, clamped_offset, max_visible);
        if total_local > max_visible {
            emit_scroll_controls(writer, context, node.child(4), slice.start, slice.end, total_local);
        }
        for (index, branch) in local[slice].iter().enumerate() {
            emit_branch_row(writer, context, node.child(10 + index as u64), branch, true);
        }
    }
    if !remote.is_empty() {
        let remote_base = 10_000_u64;
        let lbl = tr("git-branch-section-remote");
        writer.text_styled(node.child(remote_base), context.styles.text.dim, &lbl);
        let r_offset = scroll_offset.min(remote.len().saturating_sub(max_visible));
        let slice = branch_virtual_slice(remote.len(), r_offset, max_visible);
        for (index, branch) in remote[slice].iter().enumerate() {
            emit_branch_row(writer, context, node.child(remote_base + 1 + index as u64), branch, false);
        }
    }
    if let Some(fallback) = create_branch_fallback_label(
        context.view.branches.local(),
        context.view.branches.remote(),
        query,
    ) {
        let fb_node = node.child(50_000);
        writer.begin_container(fb_node, context.styles.shell.controls.menu_item);
        writer.on_click(command_action(context, Command::ToggleNewBranchInput));
        writer.icon(fb_node.child(1), IconId::Plus, context.styles.text.accent);
        writer.text_styled(fb_node.child(2), context.styles.text.accent, &fallback);
        writer.end();
    } else if local.is_empty() && remote.is_empty() {
        let empty = tr("git-branch-empty");
        writer.text_styled(node.child(60_000), context.styles.text.dim, &empty);
    }
}

/// Emits compact prev/next paging controls so lists exceeding one viewport remain 100% reachable.
fn emit_scroll_controls(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    start: usize,
    end: usize,
    total: usize,
) {
    let summary = format!("{}-{} / {total}", start.saturating_add(1), end);
    writer.container(node, context.styles.shell.frame.fit_row, |w| {
        w.text_styled(node.child(1), context.styles.text.dim, &summary);
        w.begin_container(node.child(2), context.styles.shell.controls.header_icon_button);
        w.on_click(context.routes.extra_w9.branch_scroll_page.bind(0));
        w.text_static(node.child(3), context.styles.text.muted, "↑");
        w.end();
        w.begin_container(node.child(4), context.styles.shell.controls.header_icon_button);
        w.on_click(context.routes.extra_w9.branch_scroll_page.bind(1));
        w.text_static(node.child(5), context.styles.text.muted, "↓");
        w.end();
    });
}

/// Emits one clickable branch row with current marker, ahead/behind counts, and worktree badge.
fn emit_branch_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    is_local: bool,
) {
    let ref_id = context.intern(branch.full_ref());
    let name_style = if branch.is_current() {
        context.styles.text.accent
    } else if branch.occupied_by_other_worktree() {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    if !branch.is_current() {
        writer.on_click(context.routes.checkout_branch.bind(ref_id));
    }
    writer.a11y(SemanticRole::ListItem, branch.name());
    let has_sync = branch.ahead() > 0 || branch.behind() > 0;
    let has_wt = branch.occupied_by_other_worktree();
    let show_local_ops = is_local && !branch.is_current() && !has_wt;
    let max_name_chars = match (has_sync, has_wt, show_local_ops) {
        (_, _, true) => 16,
        (true, true, false) => 16,
        (true, false, false) | (false, true, false) => 22,
        (false, false, false) => 30,
    };
    let display_name = truncate_branch_name(branch.name(), max_name_chars);
    let marker = if branch.is_current() { "●" } else { " " };
    writer.text_static(row.child(1), name_style, marker);
    writer.text_styled(row.child(2), name_style, &display_name);
    if has_sync || has_wt || show_local_ops {
        spacer(writer, context, row.child(3));
    }
    if has_sync {
        let sync = format!("↑{} ↓{}", branch.ahead(), branch.behind());
        writer.text_styled(row.child(4), context.styles.text.muted, &sync);
    }
    if has_wt {
        writer.text_static(row.child(5), context.styles.text.warn, "WT");
    }
    if show_local_ops {
        let star = if context.shell.w6.branch_prefs.favorites.contains(branch.full_ref()) {
            "★"
        } else {
            "☆"
        };
        let fav_lbl = tr_args("git-branch-favorite-a11y", &[("branch", ArgValue::Str(branch.name()))]);
        let merge_lbl = tr_args("git-branch-merge-a11y", &[("branch", ArgValue::Str(branch.name()))]);
        let del_lbl = tr_args("git-branch-delete-a11y", &[("branch", ArgValue::Str(branch.name()))]);
        writer.begin_container(row.child(8), context.styles.shell.git_diff.diff_icon_btn);
        writer.on_click(context.routes.extra_w9.branch_toggle_favorite.bind(ref_id));
        writer.a11y(SemanticRole::ToggleButton, &fav_lbl);
        writer.text_static(row.child(9), context.styles.text.accent, star);
        writer.end();
        super::super::common::icon_source_button_a11y(
            writer,
            row.child(6),
            context.styles.shell.git_diff.diff_icon_btn,
            KodeIcon::GitPull.source(),
            context.styles.text.muted,
            context.routes.extra_w9.branch_merge.bind(ref_id),
            (SemanticRole::Button, &merge_lbl),
        );
        super::super::common::icon_button_a11y(
            writer,
            row.child(7),
            context.styles.shell.git_diff.diff_icon_btn,
            IconId::Trash,
            context.styles.text.muted,
            context.routes.extra_w9.branch_delete.bind(ref_id),
            (SemanticRole::Button, &del_lbl),
        );
    }
    writer.end();
}

/// Formats a detached `HEAD` label via Fluent with a 7-character short OID.
fn format_detached_head(oid: &str) -> String {
    let short = oid.get(..7).unwrap_or(oid);
    tr_args("git-branch-detached-at", &[("short", ArgValue::Str(short))])
}

/// Truncates a long branch name cleanly at Unicode character boundaries to prevent badge overlap.
fn truncate_branch_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "branch_tests.rs"]
mod tests;
