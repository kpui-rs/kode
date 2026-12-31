// @author kongweiguang
#![deny(unsafe_code)]

//! Compact quick-action header strip (`+ New Branch…`, `Fetch`, `Pull`, `Push`) for the
//! topbar Branch Popup, always targeting the currently active repository.

use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions::{
    ACTION_QUICK_FETCH, encode_branch_action,
};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

use super::super::branch_actions::BRANCH_LIST_WIDTH_PX;
use super::widgets::{apply_fixed_size, emit_repo_color_square};

const STRIP_HEIGHT_PX: f32 = 26.0;
const REPO_HEADER_HEIGHT_PX: f32 = 18.0;

/// Returns whether the workspace has at least one Git repository available for quick actions.
fn has_any_repo(context: &RenderContext<'_>) -> bool {
    let multi = &context.shell.w6.git_multi;
    !multi.repos.is_empty()
        || !context.view.branches.local().is_empty()
        || !context.view.branches.remote().is_empty()
        || (!context.view.branch.trim().is_empty() && context.view.branch != "No repository")
}

/// Emits the compact quick-action header strip and optional multi-repo active indicator.
pub(super) fn emit_quick_action_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    if !has_any_repo(context) {
        return;
    }
    let multi = &context.shell.w6.git_multi;
    if multi.is_multi_repo()
        && let Some(active) = multi.active_repo()
    {
        emit_active_repo_caption(writer, context, node.child(1), &active.name, &active.branch);
    }
    let busy = context.shell.branch_flow.is_busy();
    let noop = command_action(context, Command::Noop);
    let new_action = if busy {
        noop
    } else {
        command_action(context, Command::ToggleNewBranchInput)
    };
    let fetch_action = if busy {
        noop
    } else {
        context
            .routes
            .extra_w9
            .branch_toggle_menu
            .bind(encode_branch_action(ACTION_QUICK_FETCH, 0))
    };
    let pull_action = if busy {
        noop
    } else {
        command_action(context, Command::UpdateProject)
    };
    let push_action = if busy {
        noop
    } else {
        command_action(context, Command::PushCurrentBranch)
    };
    let pull_label = if context.shell.w6.branch_alt_held {
        tr("git-branch-pull-rebase")
    } else {
        tr("git-branch-pull")
    };
    let buttons = [
        (KodeIcon::Plus, tr("git-branch-action-new"), new_action),
        (KodeIcon::Refresh, tr("git-branch-fetch"), fetch_action),
        (KodeIcon::GitPull, pull_label, pull_action),
        (KodeIcon::GitPush, tr("git-branch-push"), push_action),
    ];

    writer.begin_container(node.child(2), context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, BRANCH_LIST_WIDTH_PX, STRIP_HEIGHT_PX);
    for (idx, (icon, label, action)) in buttons.into_iter().enumerate() {
        emit_strip_button(
            writer,
            context,
            node.child(10 + idx as u64),
            icon,
            &label,
            action,
            busy,
        );
    }
    writer.end();
}

/// Emits a compact single-line caption identifying the active repo in multi-repo workspaces.
fn emit_active_repo_caption(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    repo_name: &str,
    branch: &str,
) {
    let summary = if branch.trim().is_empty() {
        repo_name.to_owned()
    } else {
        format!("{repo_name} · {branch}")
    };
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, BRANCH_LIST_WIDTH_PX, REPO_HEADER_HEIGHT_PX);
    writer.a11y(SemanticRole::Region, &summary);
    emit_repo_color_square(writer, context, node.child(1), repo_name);
    writer.text_styled(node.child(2), context.styles.text.muted, &summary);
    writer.end();
}

/// Emits one crisp icon+label button inside the compact quick-action header strip.
fn emit_strip_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    label: &str,
    action: BoundAction,
    busy: bool,
) {
    let fg_style = if busy {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.begin_container(node, context.styles.shell.controls.button);
    if let Ok(over) =
        LayoutOverride::new_checked(0.0, 22.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(over);
    }
    if busy {
        writer.set_disabled(true);
    } else {
        writer.on_click(action);
    }
    writer.a11y(SemanticRole::Button, label);
    writer.icon_source(node.child(1), icon.source(), fg_style);
    apply_fixed_size(writer, 12.0, 12.0);
    writer.text_styled(node.child(2), fg_style, label);
    writer.end();
}
