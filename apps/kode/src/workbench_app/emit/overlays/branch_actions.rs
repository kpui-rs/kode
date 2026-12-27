// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "WP-E5 modal/drawer emitters wired progressively alongside topbar branch picker actions"
)]

//! Dialog descriptors and emitters for Smart Checkout, Force Delete (`-D`), Remotes CRUD,
//! Tag creation, Stash Manager, and First-Class Git Worktrees.

use kode_core::i18n::ArgValue;
use kode_git::{
    BranchEntry, RemoteEntry, SmartCheckoutPlan, StashEntry, TagEntry, WorktreeEntry,
    score_branch_query,
};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use crate::workbench_app::chrome::tokens::{BRANCH_PICKER_MAX_HEIGHT_PX, BRANCH_ROW_HEIGHT_PX};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_args};

/// Deterministic inner content width of the branch popover list, matching the IDEA popup grid.
pub(crate) const BRANCH_LIST_WIDTH_PX: f32 = 330.0;
const BRANCH_ANCHOR_TOP_PX: f32 = 42.0;
const BRANCH_BOTTOM_MARGIN_PX: f32 = 12.0;
const BRANCH_CHROME_PX: f32 = 196.0;
const BRANCH_NEW_FORM_PX: f32 = 132.0;
const BRANCH_ROW_GAP_PX: f32 = 2.0;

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
    let pitch = BRANCH_ROW_HEIGHT_PX + BRANCH_ROW_GAP_PX;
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
    count * BRANCH_ROW_HEIGHT_PX + (count - 1.0) * BRANCH_ROW_GAP_PX
}



/// Confirmation state when deleting an unmerged branch or blocking a worktree-occupied branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForceDeletePrompt {
    pub(crate) branch_name: String,
    pub(crate) full_ref: String,
    pub(crate) unique_commit_count: usize,
    pub(crate) blocking_worktree_path: Option<String>,
}

/// Three-way Smart Checkout prompt raised when switching branches with dirty local changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SmartCheckoutPrompt {
    pub(crate) target_branch: String,
    pub(crate) dirty_file_count: usize,
}

impl SmartCheckoutPrompt {
    /// Resolves the typed [`SmartCheckoutPlan`] for the selected button index.
    #[must_use]
    pub(crate) fn plan_for_choice(&self, choice: SmartCheckoutChoice) -> SmartCheckoutPlan {
        match choice {
            SmartCheckoutChoice::CarryChanges => SmartCheckoutPlan::CarryChanges,
            SmartCheckoutChoice::StashAndSwitch => SmartCheckoutPlan::StashAndSwitch {
                stash_message: tr_args(
                    "git-branch-smart-checkout-msg",
                    &[("branch", ArgValue::Str(&self.target_branch))],
                ),
            },
            SmartCheckoutChoice::Cancel => SmartCheckoutPlan::Abort,
        }
    }
}

/// User selection inside the Smart Checkout confirmation dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SmartCheckoutChoice {
    CarryChanges,
    StashAndSwitch,
    Cancel,
}

/// Emits the Force Delete (`-D`) confirmation card (or active-worktree blocker).
pub(crate) fn emit_force_delete_prompt(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    prompt: &ForceDeletePrompt,
    confirm_force: Option<BoundAction>,
    cancel: Option<BoundAction>,
) {
    writer.container(node, context.styles.shell.dock.commit_footer, |w| {
        if let Some(wt_path) = &prompt.blocking_worktree_path {
            let msg = tr_args(
                "git-branch-worktree-blocked",
                &[
                    ("branch", ArgValue::Str(&prompt.branch_name)),
                    ("path", ArgValue::Str(wt_path)),
                ],
            );
            w.text_styled(node.child(1), context.styles.text.error, &msg);
        } else {
            let msg = tr_args(
                "git-branch-force-delete-confirm",
                &[
                    ("branch", ArgValue::Str(&prompt.branch_name)),
                    ("count", ArgValue::Int(prompt.unique_commit_count as i64)),
                ],
            );
            w.text_styled(node.child(1), context.styles.text.warn, &msg);
            if let Some(act) = confirm_force {
                w.begin_container(
                    node.child(2),
                    context.styles.shell.controls.header_icon_button,
                );
                w.on_click(act);
                let force_label = tr("git-branch-force-delete");
                w.text_styled(node.child(3), context.styles.text.error, &force_label);
                w.end();
            }
        }
        if let Some(act) = cancel {
            w.begin_container(
                node.child(4),
                context.styles.shell.controls.header_icon_button,
            );
            w.on_click(act);
            let cancel_label = tr("common-cancel");
            w.text_styled(node.child(5), context.styles.text.muted, &cancel_label);
            w.end();
        }
    });
}

/// Emits the Smart Checkout 3-way modal when dirty local edits conflict with branch switching.
pub(crate) fn emit_smart_checkout_prompt(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    prompt: &SmartCheckoutPrompt,
    carry: Option<BoundAction>,
    stash_switch: Option<BoundAction>,
    cancel: Option<BoundAction>,
) {
    let title = tr_args(
        "git-branch-smart-checkout-title",
        &[
            ("branch", ArgValue::Str(&prompt.target_branch)),
            ("count", ArgValue::Int(prompt.dirty_file_count as i64)),
        ],
    );
    let carry_label = tr("git-branch-smart-carry");
    let stash_label = tr("git-branch-smart-stash");
    let cancel_label = tr("common-cancel");
    writer.container(node, context.styles.shell.dock.commit_footer, |w| {
        w.text_styled(node.child(1), context.styles.text.title, &title);
        for (idx, (label, action)) in [
            (carry_label.as_str(), carry),
            (stash_label.as_str(), stash_switch),
            (cancel_label.as_str(), cancel),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(act) = action {
                let btn = node.child(10 + idx as u64);
                w.begin_container(btn, context.styles.shell.controls.menu_item);
                w.on_click(act);
                w.text_styled(btn.child(1), context.styles.text.body, label);
                w.end();
            }
        }
    });
}

/// Emits a compact summary list of configured remotes inside the `460px` Remotes CRUD dialog.
pub(crate) fn emit_remotes_summary(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    remotes: &[RemoteEntry],
) {
    writer.container(node, context.styles.shell.dock.body, |w| {
        if remotes.is_empty() {
            let empty = tr("git-branch-no-remotes");
            w.text_styled(node.child(1), context.styles.text.dim, &empty);
            return;
        }
        for (idx, remote) in remotes.iter().enumerate() {
            let line = format!("{}  {} ({})", remote.name, remote.fetch_url, remote.push_url);
            w.text_styled(node.child(10 + idx as u64), context.styles.text.muted, &line);
        }
    });
}

/// Emits a compact summary list of tags inside the Branch Picker / Tags drawer.
pub(crate) fn emit_tags_summary(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    tags: &[TagEntry],
) {
    writer.container(node, context.styles.shell.dock.body, |w| {
        for (idx, tag) in tags.iter().enumerate() {
            let kind = if tag.annotated { "tag*" } else { "tag" };
            let line = format!("{kind}  {}", tag.name);
            w.text_styled(node.child(10 + idx as u64), context.styles.text.muted, &line);
        }
    });
}

/// Emits a compact summary list of stashes inside the `500px` Stash Manager dialog.
pub(crate) fn emit_stash_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    stashes: &[StashEntry],
) {
    writer.container(node, context.styles.shell.dock.body, |w| {
        if stashes.is_empty() {
            let empty = tr("git-branch-no-stashes");
            w.text_styled(node.child(1), context.styles.text.dim, &empty);
            return;
        }
        for (idx, stash) in stashes.iter().enumerate() {
            let line = format!(
                "{}  {} ({} files, {})",
                stash.selector, stash.message, stash.file_count, stash.relative_time
            );
            w.text_styled(node.child(10 + idx as u64), context.styles.text.muted, &line);
        }
    });
}

/// Emits linked worktree rows for the topbar Worktree popover/drawer.
pub(crate) fn emit_worktree_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    worktrees: &[WorktreeEntry],
) {
    writer.container(node, context.styles.shell.dock.body, |w| {
        let detached_lbl = tr("git-branch-detached");
        let main_lbl = tr("git-worktree-main");
        let linked_lbl = tr("git-worktree-linked");
        let locked_lbl = tr("git-worktree-locked");
        for (idx, wt) in worktrees.iter().enumerate() {
            let branch = wt.short_branch().unwrap_or(&detached_lbl);
            let tag = if wt.is_main { &main_lbl } else { &linked_lbl };
            let locked = if wt.locked_reason.is_some() {
                format!(" {locked_lbl}")
            } else {
                String::new()
            };
            let line = format!("wt: {}  ({branch}, {tag}){locked}", wt.dir_name());
            w.text_styled(node.child(10 + idx as u64), context.styles.text.muted, &line);
        }
    });
}

/// Emits favorite, merge, and delete controls for one inactive local branch row.
pub(super) fn emit_local_branch_ops(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    ref_id: u64,
) {
    use crate::icons::KodeIcon;
    use crate::workbench_app::i18n::tr_args;
    use kode_core::i18n::ArgValue;
    use kpui::prelude::{IconId, SemanticRole};

    let star = if context
        .shell
        .w6
        .branch_prefs
        .favorites
        .contains(branch.full_ref())
    {
        "★"
    } else {
        "☆"
    };
    let fav_lbl = tr_args("git-branch-favorite-a11y", &[("branch", ArgValue::Str(branch.name()))]);
    let merge_lbl = tr_args("git-branch-merge-a11y", &[("branch", ArgValue::Str(branch.name()))]);
    let del_lbl = tr_args("git-branch-delete-a11y", &[("branch", ArgValue::Str(branch.name()))]);
    writer.begin_container(row.child(20), context.styles.shell.git_diff.diff_icon_btn);
    writer.on_click(context.routes.extra_w9.branch_toggle_favorite.bind(ref_id));
    writer.a11y(SemanticRole::ToggleButton, &fav_lbl);
    writer.text_static(row.child(21), context.styles.text.accent, star);
    writer.end();
    super::super::common::icon_source_button_a11y(
        writer,
        row.child(22),
        context.styles.shell.git_diff.diff_icon_btn,
        KodeIcon::GitPull.source(),
        context.styles.text.muted,
        context.routes.extra_w9.branch_merge.bind(ref_id),
        (SemanticRole::Button, &merge_lbl),
    );
    super::super::common::icon_button_a11y(
        writer,
        row.child(23),
        context.styles.shell.git_diff.diff_icon_btn,
        IconId::Trash,
        context.styles.text.muted,
        context.routes.extra_w9.branch_delete.bind(ref_id),
        (SemanticRole::Button, &del_lbl),
    );
}
