// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "WP-E5 modal/drawer emitters wired progressively alongside topbar branch picker actions"
)]

//! Dialog descriptors and emitters for Smart Checkout, Force Delete (`-D`), Remotes CRUD,
//! Tag creation, Stash Manager, and First-Class Git Worktrees.

use kode_core::i18n::ArgValue;
use kode_git::{RemoteEntry, SmartCheckoutPlan, StashEntry, TagEntry, WorktreeEntry};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_args};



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
    branch: &kode_git::BranchEntry,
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
