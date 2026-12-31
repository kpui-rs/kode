// @author kongweiguang

//! Branch popup filter input, searchable quick actions, and live new-branch form.

use kode_core::i18n::ArgValue;
use kode_git::commit_flow::{BranchNameIssue, validate_branch_name};
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions::{
    ACTION_QUICK_FETCH, encode_branch_action,
};
use crate::workbench_app::emit::common::{command_action, spacer, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

use super::super::super::common::RenderContext;
use super::super::branch_actions::BRANCH_LIST_WIDTH_PX;
use super::super::branch_actions::nav::{self, NavTarget, QuickActionId};
use super::widgets::{
    BranchActionGlyph, apply_fixed_size, emit_action_glyph, emit_fixed_spacer, emit_section_divider,
};

/// Exact icon descriptor for each action row matching the reference topbar popup.
#[derive(Clone, Copy)]
enum QuickActionIcon {
    Glyph(BranchActionGlyph),
    Icon(KodeIcon),
    Blank,
}

/// Emits the search row (`height: 28px`) with right-side `24×24` Update and Settings icon buttons.
pub(super) fn emit_filter_input(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let a11y_lbl = tr("git-branch-filter-a11y");
    let placeholder = tr("git-branch-filter-placeholder");
    let fetch_lbl = tr("git-branch-fetch");
    let settings_lbl = tr("topbar-a11y-settings");
    let busy = context.shell.branch_flow.is_busy();
    let muted_color = context.shell.theme.colors().text_muted;
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, BRANCH_LIST_WIDTH_PX, 34.0);
    writer.begin_container(node.child(1), context.styles.shell.dock.input);
    if let Ok(over) =
        LayoutOverride::new_checked(0.0, 28.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(over);
    }
    writer.on_click(command_action(context, Command::FocusBranchFilter));
    writer.a11y(SemanticRole::TextBox, &a11y_lbl);
    writer.icon_source(
        node.child(2),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    apply_fixed_size(writer, 14.0, 14.0);
    if context.shell.branch_filter.is_empty() {
        writer.text_styled(node.child(3), context.styles.text.dim, &placeholder);
    } else {
        writer.text_styled(
            node.child(3),
            context.styles.text.body,
            &context.shell.branch_filter,
        );
    }
    writer.end();
    let fetch_action = if busy {
        command_action(context, Command::Noop)
    } else {
        context
            .routes
            .extra_w9
            .branch_toggle_menu
            .bind(encode_branch_action(ACTION_QUICK_FETCH, 0))
    };
    writer.begin_container(node.child(4), context.styles.shell.controls.icon_button);
    apply_fixed_size(writer, 24.0, 24.0);
    writer.on_click(fetch_action);
    writer.a11y(SemanticRole::Button, &fetch_lbl);
    emit_action_glyph(
        writer,
        context,
        node.child(4).child(1),
        BranchActionGlyph::HeaderUpdate,
        muted_color,
    );
    writer.end();
    writer.begin_container(node.child(5), context.styles.shell.controls.icon_button);
    apply_fixed_size(writer, 24.0, 24.0);
    writer.on_click(command_action(context, Command::ToggleSettings));
    writer.a11y(SemanticRole::Button, &settings_lbl);
    writer.icon_source(
        node.child(5).child(1),
        KodeIcon::Settings.source(),
        context.styles.text.muted,
    );
    apply_fixed_size(writer, 15.0, 15.0);
    writer.end();
    writer.end();
}

/// Builds the two action sections matching `ref-4`: 3 global VCS rows + 3 branch/worktree rows.
fn quick_action_rows(
    context: &RenderContext<'_>,
) -> [(QuickActionIcon, String, &'static str, BoundAction, bool); 6] {
    let busy = context.shell.branch_flow.is_busy();
    let noop = command_action(context, Command::Noop);
    let act = |cmd| if busy { noop } else { command_action(context, cmd) };
    let update_lbl = if context.shell.w6.branch_alt_held {
        tr("git-branch-pull-rebase")
    } else {
        tr("git-branch-action-update")
    };
    let worktree_action = if busy {
        noop
    } else {
        context.routes.extra_w9.branch_worktrees.bind(0)
    };
    let checkout_tag = if busy {
        noop
    } else {
        context.routes.extra_w9.branch_checkout_tag.bind(0)
    };
    [
        (
            QuickActionIcon::Glyph(BranchActionGlyph::UpdateDownLeft),
            update_lbl,
            "Ctrl+T",
            act(Command::UpdateProject),
            false,
        ),
        (
            QuickActionIcon::Icon(KodeIcon::GitCommit),
            tr("git-branch-action-commit"),
            "Ctrl+K",
            act(Command::OpenCommit),
            false,
        ),
        (
            QuickActionIcon::Glyph(BranchActionGlyph::PushUpRight),
            tr("git-branch-action-push"),
            "Ctrl+Shift+K",
            act(Command::PushCurrentBranch),
            false,
        ),
        (
            QuickActionIcon::Icon(KodeIcon::Plus),
            tr("git-branch-action-new"),
            "Ctrl+Alt+N",
            act(Command::ToggleNewBranchInput),
            true,
        ),
        (
            QuickActionIcon::Icon(KodeIcon::Worktree),
            tr("git-branch-action-new-worktree"),
            "",
            worktree_action,
            false,
        ),
        (
            QuickActionIcon::Blank,
            tr("git-branch-checkout-tag"),
            "",
            checkout_tag,
            false,
        ),
    ]
}

/// Emits Section 1 (global VCS) and Section 2 (branch/worktree) filtered by search text.
pub(super) fn emit_quick_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    let has_any_repo = !multi.repos.is_empty()
        || !context.view.branches.local().is_empty()
        || !context.view.branches.remote().is_empty()
        || (!context.view.branch.trim().is_empty() && context.view.branch != "No repository");
    if !has_any_repo {
        return;
    }
    let muted_color = context.shell.theme.colors().text_muted;
    let action_ids = [
        QuickActionId::UpdateProject,
        QuickActionId::Commit,
        QuickActionId::Push,
        QuickActionId::NewBranch,
        QuickActionId::NewWorktree,
        QuickActionId::CheckoutTag,
    ];
    let mut emitted = 0_u64;
    for (index, (icon, label, shortcut, bound, separator_before)) in
        quick_action_rows(context).into_iter().enumerate()
    {
        if !branch_action_matches(&context.shell.branch_filter, &label, shortcut) {
            continue;
        }
        let row = node.child(index as u64 + 1);
        if separator_before && emitted > 0 {
            emit_separator(writer, context, row.child(10));
        }
        let is_selected = nav::is_selected(
            context.shell,
            &context.view.branches,
            &context.view.branch,
            &NavTarget::QuickAction(action_ids[index]),
        );
        let row_style = if is_selected {
            context.styles.shell.dock.tree_row_selected
        } else {
            context.styles.shell.controls.menu_item
        };
        writer.begin_container(row, row_style);
        if let Ok(over) =
            LayoutOverride::new_checked(0.0, 28.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
        {
            writer.set_layout_override(over);
        }
        writer.on_click(bound);
        writer.a11y(SemanticRole::MenuItem, &label);
        match icon {
            QuickActionIcon::Glyph(glyph) => {
                emit_action_glyph(writer, context, row.child(1), glyph, muted_color);
            }
            QuickActionIcon::Icon(kode_icon) => {
                writer.icon_source(
                    row.child(1),
                    kode_icon.source(),
                    context.styles.text.muted,
                );
                apply_fixed_size(writer, 16.0, 16.0);
            }
            QuickActionIcon::Blank => {
                emit_fixed_spacer(writer, context, row.child(1), 16.0);
            }
        }
        writer.text_styled(row.child(2), context.styles.text.body, &label);
        if !shortcut.is_empty() {
            spacer(writer, context, row.child(3));
            writer.text_static(row.child(4), context.styles.text.dim, shortcut);
        }
        writer.end();
        emitted = emitted.saturating_add(1);
    }
}

/// Matches action labels and shortcut hints against the live branch search text.
pub(crate) use nav::branch_action_matches;

/// Emits the crisp one-pixel full-width divider used between Branch Popup sections.
pub(super) fn emit_separator(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    emit_section_divider(writer, context, node, BRANCH_LIST_WIDTH_PX);
}

/// Emits the inline new-branch creation form with live validation and tracking hints.
#[allow(
    clippy::too_many_lines,
    reason = "One form emitter keeps validation, tracking hint, and create/switch choices aligned"
)]
pub(super) fn emit_new_branch_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    if !context.shell.new_branch_open {
        return;
    }
    let form = node.child(2);
    let placeholder = tr("git-branch-name-placeholder");
    let checkout_lbl = tr("git-branch-checkout-after");
    let create_lbl = tr("git-branch-create");
    let cancel_lbl = tr("git-commit-cancel");
    let trimmed = context.shell.new_branch_name.trim();
    let validation = (!trimmed.is_empty()).then(|| validate_branch_name(trimmed));
    let existing_local = context
        .view
        .branches
        .local()
        .iter()
        .find(|branch| branch.name() == trimmed);
    let remote_tracking = remote_tracking_for_name(context, trimmed);
    let can_create =
        validation.as_ref().is_some_and(|result| result.is_ok()) && existing_local.is_none();
    writer.container(form, context.styles.shell.dock.commit_footer, |writer| {
        if let Some((_, short_oid)) = context.shell.w6.pending_branch_base.as_ref() {
            let base_label = tr_args(
                "git-branch-base-commit",
                &[("short", ArgValue::Str(short_oid))],
            );
            writer.text_styled(form.child(10), context.styles.text.accent, &base_label);
        }
        writer.begin_container(form.child(1), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::Noop));
        if context.shell.new_branch_name.is_empty() {
            writer.text_styled(form.child(2), context.styles.text.dim, &placeholder);
        } else {
            writer.text_styled(
                form.child(2),
                context.styles.text.body,
                &context.shell.new_branch_name,
            );
        }
        writer.end();

        writer.begin_container(form.child(3), context.styles.shell.frame.topbar_group);
        writer.on_click(command_action(context, Command::ToggleNewBranchCheckout));
        writer.a11y(SemanticRole::CheckBox, &checkout_lbl);
        let glyph = if context.shell.new_branch_checkout {
            "☑"
        } else {
            "☐"
        };
        writer.text_static(form.child(4), context.styles.text.accent, glyph);
        writer.text_styled(form.child(5), context.styles.text.body, &checkout_lbl);
        writer.end();

        if let Some(issue) = validation.as_ref().and_then(|result| result.err()) {
            let detail = localized_branch_name_issue(issue);
            writer.text_styled(form.child(6), context.styles.text.error, &detail);
        } else if let Some(error) = &context.shell.new_branch_error {
            writer.text_styled(form.child(6), context.styles.text.error, error);
        } else if existing_local.is_some() {
            writer.text_styled(
                form.child(6),
                context.styles.text.warn,
                &tr("git-branch-already-exists"),
            );
        } else if let Some(upstream) = remote_tracking.as_deref() {
            let hint = tr_args(
                "git-branch-tracking-hint",
                &[("upstream", ArgValue::Str(upstream))],
            );
            writer.text_styled(form.child(6), context.styles.text.accent, &hint);
        }

        writer.container(
            form.child(7),
            context.styles.shell.frame.fit_row,
            |writer| {
                if let Some(local) = existing_local {
                    let switch_lbl = tr("git-branch-switch");
                    let ref_id = context.intern(local.full_ref());
                    text_button(
                        writer,
                        form.child(8),
                        context.styles.shell.controls.button_for(&switch_lbl, true),
                        &switch_lbl,
                        context.styles.text.white,
                        context.routes.checkout_branch.bind(ref_id),
                    );
                } else if can_create {
                    text_button(
                        writer,
                        form.child(8),
                        context.styles.shell.controls.button_for(&create_lbl, true),
                        &create_lbl,
                        context.styles.text.white,
                        command_action(context, Command::ConfirmNewBranch),
                    );
                }
                text_button(
                    writer,
                    form.child(9),
                    context.styles.shell.controls.button_for(&cancel_lbl, false),
                    &cancel_lbl,
                    context.styles.text.body,
                    command_action(context, Command::CancelNewBranch),
                );
            },
        );
    });
}

/// Finds one unambiguous remote-tracking ref whose local branch name matches `name`.
fn remote_tracking_for_name(context: &RenderContext<'_>, name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let mut matches: Vec<&str> = context
        .view
        .branches
        .remote()
        .iter()
        .filter_map(|branch| {
            let rest = branch.full_ref().strip_prefix("refs/remotes/")?;
            let (_remote, local) = rest.split_once('/')?;
            (local == name).then_some(branch.full_ref())
        })
        .collect();
    if matches
        .iter()
        .any(|candidate| candidate.starts_with("refs/remotes/origin/"))
    {
        return matches
            .into_iter()
            .find(|candidate| candidate.starts_with("refs/remotes/origin/"))
            .map(str::to_owned);
    }
    (matches.len() == 1).then(|| matches.remove(0).to_owned())
}

/// Maps every `BranchNameIssue` variant to its localized Fluent message key.
fn localized_branch_name_issue(issue: BranchNameIssue) -> String {
    let key = match issue {
        BranchNameIssue::Empty => "git-w26-branch-err-empty",
        BranchNameIssue::LeadingDash => "git-w26-branch-err-leading-dash",
        BranchNameIssue::ReservedHead => "git-w26-branch-err-reserved-head",
        BranchNameIssue::LeadingSlash => "git-w26-branch-err-leading-slash",
        BranchNameIssue::TrailingSlash => "git-w26-branch-err-trailing-slash",
        BranchNameIssue::ConsecutiveSlash => "git-w26-branch-err-consecutive-slash",
        BranchNameIssue::DotComponent => "git-w26-branch-err-dot-component",
        BranchNameIssue::LockComponent => "git-w26-branch-err-lock-component",
        BranchNameIssue::TrailingDot => "git-w26-branch-err-trailing-dot",
        BranchNameIssue::ControlOrSpace => "git-w26-branch-err-control-or-space",
        BranchNameIssue::ReservedChar => "git-w26-branch-err-reserved-char",
        BranchNameIssue::DoubleDot => "git-w26-branch-err-double-dot",
        BranchNameIssue::AtBrace => "git-w26-branch-err-at-brace",
    };
    tr(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_branch_name_issues_resolve_to_localized_strings() {
        let all = [
            BranchNameIssue::Empty,
            BranchNameIssue::LeadingDash,
            BranchNameIssue::ReservedHead,
            BranchNameIssue::LeadingSlash,
            BranchNameIssue::TrailingSlash,
            BranchNameIssue::ConsecutiveSlash,
            BranchNameIssue::DotComponent,
            BranchNameIssue::LockComponent,
            BranchNameIssue::TrailingDot,
            BranchNameIssue::ControlOrSpace,
            BranchNameIssue::ReservedChar,
            BranchNameIssue::DoubleDot,
            BranchNameIssue::AtBrace,
        ];
        for issue in all {
            let localized = localized_branch_name_issue(issue);
            assert!(!localized.trim().is_empty(), "empty label for {issue:?}");
            assert!(
                !localized.contains("[[MISSING:"),
                "missing translation for {issue:?}: {localized}"
            );
        }
        assert!(localized_branch_name_issue(BranchNameIssue::AtBrace).contains("@{"));
    }
}
