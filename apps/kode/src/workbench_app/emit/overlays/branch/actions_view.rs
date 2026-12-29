// @author kongweiguang

//! Branch popup filter input, searchable quick actions, and live new-branch form.

use kode_core::i18n::ArgValue;
use kode_git::commit_flow::validate_branch_name;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{command_action, g3_action, spacer, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{Command, G3Command};

use super::super::super::common::RenderContext;

/// Emits the IDEA-style branch filter row with inline Fetch and Settings icon buttons.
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
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        writer.begin_container(node.child(1), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::FocusBranchFilter));
        writer.a11y(SemanticRole::TextBox, &a11y_lbl);
        writer.icon_source(
            node.child(2),
            KodeIcon::Search.source(),
            context.styles.text.muted,
        );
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
            g3_action(context, G3Command::GitLogFetch)
        };
        crate::workbench_app::emit::common::icon_source_button_a11y(
            writer,
            node.child(4),
            context.styles.shell.controls.icon_button,
            KodeIcon::Refresh.source(),
            context.styles.text.muted,
            fetch_action,
            (SemanticRole::Button, &fetch_lbl),
        );
        crate::workbench_app::emit::common::icon_source_button_a11y(
            writer,
            node.child(5),
            context.styles.shell.controls.icon_button,
            KodeIcon::Settings.source(),
            context.styles.text.muted,
            command_action(context, Command::ToggleSettings),
            (SemanticRole::Button, &settings_lbl),
        );
    });
}

/// Builds the IDEA-style branch popup quick-action rows (Group 1 + Group 2).
fn quick_action_rows(
    context: &RenderContext<'_>,
) -> [(KodeIcon, String, &'static str, kpui::prelude::BoundAction, bool); 5] {
    let busy = context.shell.branch_flow.is_busy();
    let noop = command_action(context, Command::Noop);
    let act = |cmd| if busy { noop } else { command_action(context, cmd) };
    let update_lbl = if context.shell.w6.branch_alt_held {
        tr("git-branch-pull-rebase")
    } else {
        tr("git-branch-action-update")
    };
    let checkout_tag = if busy {
        noop
    } else {
        context.routes.extra_w9.branch_checkout_tag.bind(0)
    };
    [
        (KodeIcon::GitPull, update_lbl, "Ctrl+T", act(Command::UpdateProject), false),
        (KodeIcon::GitCommit, tr("git-branch-action-commit"), "Ctrl+K", act(Command::OpenCommit), false),
        (KodeIcon::GitPush, tr("git-branch-action-push"), "Ctrl+Shift+K", act(Command::PushCurrentBranch), false),
        (KodeIcon::Plus, tr("git-branch-action-new"), "Ctrl+Alt+N", act(Command::ToggleNewBranchInput), true),
        (KodeIcon::Tag, "Checkout Tag or Revision…".to_owned(), "", checkout_tag, false), // I18N-ALLOW: pending shared FTL key
    ]
}

/// Emits the IDEA-style vertical Git actions and filters them with the branch search query.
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
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        writer.on_click(bound);
        writer.a11y(SemanticRole::MenuItem, &label);
        writer.icon_source(row.child(1), icon.source(), context.styles.text.muted);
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
pub(crate) fn branch_action_matches(query: &str, label: &str, shortcut: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty()
        || label.to_lowercase().contains(&needle)
        || shortcut.to_lowercase().contains(&needle)
}

/// Emits the shared one-pixel divider used between Git action groups and branch sections.
pub(super) fn emit_separator(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.controls.menu_separator);
    writer.end();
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
            writer.text_styled(
                form.child(6),
                context.styles.text.error,
                issue.detail(), // I18N-ALLOW: validation detail pending shared FTL key
            );
        } else if let Some(error) = &context.shell.new_branch_error {
            writer.text_styled(form.child(6), context.styles.text.error, error);
        } else if existing_local.is_some() {
            writer.text_styled(
                form.child(6),
                context.styles.text.warn,
                "Branch already exists", // I18N-ALLOW: pending shared FTL key
            );
        } else if let Some(upstream) = remote_tracking.as_deref() {
            let hint = format!("tracking {upstream}"); // I18N-ALLOW: pending shared FTL key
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
