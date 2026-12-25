// @author kongweiguang
#![deny(unsafe_code)]

//! `520x480` Multi-Repo Push Preview dialog showing outgoing commits, `-u` badge, and force guard.

use kode_git::{OutgoingRepoPreview, summarize_push_previews};
use kpui::prelude::SlotWriter;

use crate::workbench_app::emit::common::{RenderContext, key, text_button};
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;

/// Approved modal width for the Multi-Repo Push Preview dialog.
#[allow(dead_code, reason = "Blueprint Push Preview modal dimension constant.")]
pub(crate) const PUSH_PREVIEW_WIDTH_PX: f32 = 520.0;
/// Approved maximum modal height for the Multi-Repo Push Preview dialog.
#[allow(dead_code, reason = "Blueprint Push Preview modal dimension constant.")]
pub(crate) const PUSH_PREVIEW_MAX_HEIGHT_PX: f32 = 480.0;

/// Emits the Multi-Repo Push Preview dialog when `shell.push_preview_open` is active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.push_preview_open {
        return;
    }
    let root = key("kode/overlay/push-preview");
    let previews = context.shell.outgoing_push_previews.as_slice();
    let summary = summarize_push_previews(previews);
    writer.begin_container(root, context.styles.shell.controls.popup_scrim);
    writer.on_click(
        context
            .routes
            .commit_e2
            .bind(CommitE2Msg::ClosePushPreview.encode()),
    );
    let card = root.child(1);
    writer.container(card, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_static(card.child(1), context.styles.text.title, "推送预览 (Push Preview)");
        emit_repo_list(writer, context, card.child(10), previews);
        writer.container(card.child(90), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                card.child(91),
                context.styles.shell.controls.button_for("取消", false),
                "取消",
                context.styles.text.body,
                context
                    .routes
                    .commit_e2
                    .bind(CommitE2Msg::ClosePushPreview.encode()),
            );
            let push_label = format!("推送 {} 个提交", summary.total_commits);
            text_button(
                writer,
                card.child(92),
                context.styles.shell.controls.button_for(&push_label, true),
                &push_label,
                context.styles.text.white,
                super::super::common::command_action(
                    context,
                    crate::workbench_app::messages::Command::CommitAndPush,
                ),
            );
        });
    });
    writer.end();
}

fn emit_repo_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    list_node: kpui::prelude::NodeKey,
    previews: &[OutgoingRepoPreview],
) {
    if previews.is_empty() {
        writer.text_static(list_node.child(1), context.styles.text.dim, "无待推送提交");
        return;
    }
    for (idx, repo) in previews.iter().enumerate() {
        let row = list_node.child(10 + idx as u64);
        let mapping = if repo.needs_set_upstream {
            format!("{} -> {} (-u)", repo.local_branch, repo.remote_branch)
        } else {
            format!("{} -> {}", repo.local_branch, repo.remote_branch)
        };
        writer.container(row, context.styles.shell.dock.tree_row, |writer| {
            writer.text_styled(row.child(1), context.styles.text.body, &mapping);
            if repo.diverged {
                writer.text_static(row.child(2), context.styles.text.warn, "已分叉");
            }
        });
    }
}
