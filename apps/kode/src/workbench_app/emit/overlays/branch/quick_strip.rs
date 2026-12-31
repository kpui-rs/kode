// @author kongweiguang
#![deny(unsafe_code)]

//! Compact quick-action header strip (`+ New Branch…`, `Fetch`, `Pull`, `Push`) for the
//! topbar Branch Popup, always targeting the currently active repository.

use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions::{
    ACTION_QUICK_FETCH, encode_branch_action,
};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

use super::super::branch_actions::BRANCH_LIST_WIDTH_PX;
use super::widgets::{apply_fixed_size, emit_fixed_spacer, emit_repo_color_square};

const STRIP_HEIGHT_PX: f32 = 26.0;
const REPO_HEADER_HEIGHT_PX: f32 = 18.0;
/// Gap between icon glyph and label text inside every quick-action pill (`4..=6px`).
pub(super) const STRIP_ICON_TEXT_GAP_PX: f32 = 5.0;
/// Horizontal gap applied by `topbar_group` (`sp.s4()`) between adjacent strip pills.
const STRIP_PILL_GAP_PX: f32 = 4.0;
/// Horizontal overhead inside each pill: `controls.button` padding (`12+16`), border (`2`),
/// `12px` icon, and `5px` icon-to-text gap.
const STRIP_PILL_CHROME_PX: f32 = 47.0;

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
    let labels = [
        buttons[0].1.as_str(),
        buttons[1].1.as_str(),
        buttons[2].1.as_str(),
        buttons[3].1.as_str(),
    ];
    let widths = compute_strip_button_widths(labels, BRANCH_LIST_WIDTH_PX, STRIP_PILL_GAP_PX);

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
            widths[idx],
        );
    }
    writer.end();
}

/// Distributes `total_w` across four quick-action pills proportionally to label widths so the
/// strip spans the popup's full inner content width with zero trailing gap.
pub(super) fn compute_strip_button_widths(
    labels: [&str; 4],
    total_w: f32,
    gap_px: f32,
) -> [f32; 4] {
    let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    let avail = (total_w - gap_px * 3.0).max(0.0);
    let mut mins = [0.0_f32; 4];
    for (idx, label) in labels.iter().enumerate() {
        let text_w = crate::workbench_app::font_metrics::text_width_px(label, font_px);
        mins[idx] = (text_w + STRIP_PILL_CHROME_PX).ceil();
    }
    let min_sum: f32 = mins.iter().sum();
    if min_sum >= avail {
        let scale = if min_sum > 0.0 { avail / min_sum } else { 1.0 };
        let mut out = [
            (mins[0] * scale).floor(),
            (mins[1] * scale).floor(),
            (mins[2] * scale).floor(),
            0.0,
        ];
        out[3] = (avail - out[0] - out[1] - out[2]).max(0.0);
        return out;
    }
    let extra = (avail - min_sum) / 4.0;
    let mut out = [
        (mins[0] + extra).floor(),
        (mins[1] + extra).floor(),
        (mins[2] + extra).floor(),
        0.0,
    ];
    out[3] = (avail - out[0] - out[1] - out[2]).max(0.0);
    out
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
#[allow(
    clippy::too_many_arguments,
    reason = "Direct emitter keeps button layout width, gap, and disabled state co-located"
)]
fn emit_strip_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    label: &str,
    action: BoundAction,
    busy: bool,
    width_px: f32,
) {
    let fg_style = if busy {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.begin_container(node, context.styles.shell.controls.button);
    apply_fixed_size(writer, width_px, 22.0);
    if busy {
        writer.set_disabled(true);
    } else {
        writer.on_click(action);
    }
    writer.a11y(SemanticRole::Button, label);
    writer.icon_source(node.child(1), icon.source(), fg_style);
    apply_fixed_size(writer, 12.0, 12.0);
    emit_fixed_spacer(writer, context, node.child(3), STRIP_ICON_TEXT_GAP_PX);
    writer.text_styled(node.child(2), fg_style, label);
    writer.end();
}
