// @author kongweiguang
#![deny(unsafe_code)]

//! Branch picker ranking, virtual window sizing, and expandable branch action submenu.

#[path = "branch/nav.rs"]
pub(crate) mod nav;

use kode_core::i18n::ArgValue;
use kode_git::{BranchEntry, score_branch_query};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::{BRANCH_PICKER_MAX_HEIGHT_PX, BRANCH_ROW_HEIGHT_PX};
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions::{
    ACTION_COMPARE_CURRENT, ACTION_NEW_FROM_HERE, ACTION_PUSH_BRANCH, ACTION_RENAME_OPEN,
    encode_branch_action,
};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Deterministic inner content width of the branch popover list, matching the `340..360px` card.
pub(crate) const BRANCH_LIST_WIDTH_PX: f32 = 344.0;
/// Row pitch matching the `26px` compact repo and branch rows in the reference popup.
pub(crate) const BRANCH_POPUP_ROW_HEIGHT_PX: f32 = BRANCH_ROW_HEIGHT_PX + 2.0;
const BRANCH_ANCHOR_TOP_PX: f32 = 42.0;
const BRANCH_BOTTOM_MARGIN_PX: f32 = 12.0;
const BRANCH_CHROME_PX: f32 = 236.0;
const BRANCH_NEW_FORM_PX: f32 = 132.0;
const BRANCH_ROW_GAP_PX: f32 = 1.0;

/// Returns the label of the primary pull action (`Pull --rebase` while `Alt` is held).
#[cfg(test)]
#[must_use]
pub(crate) const fn pull_action_label(alt_held: bool) -> &'static str {
    if alt_held { "Pull --rebase" } else { "Pull" }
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
    let refs: Vec<(&str, &str)> = entries.iter().map(|b| (b.name(), b.full_ref())).collect();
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
    (!exact).then(|| {
        tr_args(
            "git-branch-create-fallback",
            &[("branch", ArgValue::Str(trimmed))],
        )
    })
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

/// Clamps the persisted popup scroll row against the exact number of overflowing rows.
#[must_use]
pub(crate) fn clamp_branch_popup_scroll(total: usize, visible_rows: usize, scroll: usize) -> usize {
    scroll.min(total.saturating_sub(visible_rows.max(1)))
}

/// Computes how many branch rows fit inside the current viewport without any popover overflow.
#[must_use]
pub(crate) fn branch_visible_rows(viewport_height: f32, new_branch_open: bool) -> usize {
    if !viewport_height.is_finite() || viewport_height <= 0.0 {
        return 1;
    }
    let form_reserve = if new_branch_open {
        BRANCH_NEW_FORM_PX
    } else {
        0.0
    };
    let available = (viewport_height
        - BRANCH_ANCHOR_TOP_PX
        - BRANCH_BOTTOM_MARGIN_PX
        - BRANCH_CHROME_PX
        - form_reserve)
        .max(0.0);
    let pitch = BRANCH_POPUP_ROW_HEIGHT_PX + BRANCH_ROW_GAP_PX;
    let by_viewport = ((available + BRANCH_ROW_GAP_PX) / pitch).floor() as usize;
    let by_token =
        ((BRANCH_PICKER_MAX_HEIGHT_PX + BRANCH_ROW_GAP_PX) / pitch).floor() as usize;
    by_viewport.clamp(1, by_token.max(1))
}

/// Returns the exact laid-out height of `rows` fixed branch rows separated by the card gap.
#[must_use]
pub(crate) fn branch_list_height(rows: usize) -> f32 {
    if rows == 0 {
        return 0.0;
    }
    let count = rows as f32;
    count * BRANCH_POPUP_ROW_HEIGHT_PX + (count - 1.0) * BRANCH_ROW_GAP_PX
}

/// Emits the trailing `>` chevron toggle opening this branch's action submenu.
pub(super) fn emit_submenu_toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    ref_id: u64,
    expanded: bool,
) {
    let label = tr_args(
        "git-branch-actions-for-a11y",
        &[("branch", ArgValue::Str(branch.name()))],
    );
    let chevron = if expanded {
        KodeIcon::ChevronDown
    } else {
        KodeIcon::ChevronRight
    };
    writer.begin_container(row.child(25), context.styles.shell.git_diff.diff_icon_btn);
    if let Ok(over) = kpui::prelude::LayoutOverride::new_checked(
        18.0,
        18.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
    writer.on_click(context.routes.extra_w9.branch_toggle_menu.bind(ref_id));
    writer.a11y(SemanticRole::Button, &label);
    writer.icon_source(
        row.child(25).child(1),
        chevron.source(),
        context.styles.text.muted,
    );
    if let Ok(over) = kpui::prelude::LayoutOverride::new_checked(
        12.0,
        12.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
    writer.end();
}

/// Appends merge, rebase, favorite, and delete actions to a branch submenu item list.
fn push_branch_tail_items(
    context: &RenderContext<'_>,
    branch: &BranchEntry,
    is_local: bool,
    ref_id: u64,
    items: &mut Vec<(KodeIcon, String, kpui::prelude::StyleId, kpui::prelude::BoundAction)>,
) {
    let body = context.styles.text.body;
    if !branch.is_current() {
        let merge_lbl = match context.view.branches.current_branch() {
            Some(current) if !current.is_empty() => tr_args(
                "git-branch-merge-into",
                &[
                    ("branch", ArgValue::Str(branch.name())),
                    ("current", ArgValue::Str(current)),
                ],
            ),
            _ => tr_args(
                "git-branch-merge-a11y",
                &[("branch", ArgValue::Str(branch.name()))],
            ),
        };
        items.push((KodeIcon::MergeConflict, merge_lbl, body, context.routes.extra_w9.branch_merge.bind(ref_id)));
        items.push((
            KodeIcon::GitBranch,
            tr_args("git-branch-rebase-onto", &[("branch", ArgValue::Str(branch.name()))]),
            body,
            context.routes.commit_e2.bind(CommitE2Msg::BranchRebase(ref_id).encode()),
        ));
    }
    let is_fav = context.shell.w6.branch_prefs.favorites.contains(branch.full_ref());
    let fav_lbl = if is_fav { tr("git-branch-fav-remove") } else { tr("git-branch-fav-add") };
    items.push((KodeIcon::Tag, fav_lbl, context.styles.text.warn, context.routes.extra_w9.branch_toggle_favorite.bind(ref_id)));
    if is_local && !branch.is_current() && !branch.occupied_by_other_worktree() {
        let del_lbl = tr_args("git-branch-delete-a11y", &[("branch", ArgValue::Str(branch.name()))]);
        items.push((KodeIcon::Trash, del_lbl, context.styles.text.error, context.routes.extra_w9.branch_delete.bind(ref_id)));
    }
}

/// Collects the ordered submenu actions for one branch so every git op stays reachable.
fn branch_submenu_items(
    context: &RenderContext<'_>,
    branch: &BranchEntry,
    is_local: bool,
    ref_id: u64,
) -> Vec<(KodeIcon, String, kpui::prelude::StyleId, kpui::prelude::BoundAction)> {
    let body = context.styles.text.body;
    let menu_route = &context.routes.extra_w9.branch_toggle_menu;
    let mut items = Vec::with_capacity(10);
    if !branch.is_current() && !branch.occupied_by_other_worktree() {
        items.push((KodeIcon::Check, tr("git-branch-checkout"), body, context.routes.checkout_branch.bind(ref_id)));
    }
    items.push((
        KodeIcon::Plus,
        tr("git-branch-new-from-here"),
        body,
        menu_route.bind(encode_branch_action(ACTION_NEW_FROM_HERE, ref_id)),
    ));
    if !branch.is_current() {
        items.push((
            KodeIcon::GitCommit,
            tr("git-branch-compare-current"),
            body,
            menu_route.bind(encode_branch_action(ACTION_COMPARE_CURRENT, ref_id)),
        ));
    }
    if branch.upstream().is_some() {
        items.push((KodeIcon::GitPull, tr("git-branch-action-update"), body, command_action(context, Command::UpdateProject)));
    }
    if is_local {
        items.push((
            KodeIcon::GitPush,
            tr("git-branch-push-action"),
            body,
            menu_route.bind(encode_branch_action(ACTION_PUSH_BRANCH, ref_id)),
        ));
        items.push((
            KodeIcon::Rename,
            tr("git-branch-rename"),
            body,
            menu_route.bind(encode_branch_action(ACTION_RENAME_OPEN, ref_id)),
        ));
    }
    push_branch_tail_items(context, branch, is_local, ref_id, &mut items);
    items
}

/// Emits the expanded inline action panel for one selected branch so zero actions are lost.
pub(super) fn emit_branch_submenu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panel: NodeKey,
    branch: &BranchEntry,
    is_local: bool,
    ref_id: u64,
) {
    let items = branch_submenu_items(context, branch, is_local, ref_id);
    let menu_label = tr_args(
        "git-branch-actions-for-a11y",
        &[("branch", ArgValue::Str(branch.name()))],
    );
    writer.begin_container(panel, context.styles.shell.dock.commit_footer);
    writer.a11y(SemanticRole::Menu, &menu_label);
    for (idx, (icon, label, icon_style, action)) in items.into_iter().enumerate() {
        emit_submenu_item(writer, context, panel.child(idx as u64 + 1), icon, &label, icon_style, action);
    }
    writer.end();
}

/// Emits one clickable action row inside the expanded branch submenu.
fn emit_submenu_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    label: &str,
    icon_style: kpui::prelude::StyleId,
    action: kpui::prelude::BoundAction,
) {
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.a11y(SemanticRole::MenuItem, label);
    writer.icon_source(node.child(1), icon.source(), icon_style);
    writer.text_styled(node.child(2), context.styles.text.body, label);
    writer.end();
}
