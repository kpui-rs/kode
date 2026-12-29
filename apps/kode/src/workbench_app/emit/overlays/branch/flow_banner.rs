// @author kongweiguang

//! Branch popup banners for active operations, smart-checkout prompts, and errors.

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::{command_action, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

use super::super::super::common::RenderContext;

/// Emits active-operation, smart-checkout prompt, and error banners inside the Branch popup.
#[allow(
    clippy::too_many_lines,
    reason = "One banner emitter keeps active/prompt/error states visually ordered"
)]
pub(super) fn emit_branch_flow_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let flow = &context.shell.branch_flow;
    if let Some(prompt) = &flow.prompt {
        emit_checkout_prompt(writer, context, node.child(20), prompt);
        return;
    }
    if let Some(active) = &flow.active {
        let label = tr_args(
            "git-op-running-bg",
            &[("op", ArgValue::Str(&active.kind.label()))],
        );
        writer.container(
            node.child(10),
            context.styles.shell.dock.commit_footer,
            |w| {
                w.text_styled(node.child(11), context.styles.text.accent, &label);
                if active.cancellable {
                    let cancel_label = tr("git-commit-cancel");
                    w.container(node.child(12), context.styles.shell.frame.fit_row, |w| {
                        text_button(
                            w,
                            node.child(13),
                            context
                                .styles
                                .shell
                                .controls
                                .button_for(&cancel_label, false),
                            &cancel_label,
                            context.styles.text.body,
                            command_action(context, Command::CancelNewBranch),
                        );
                    });
                }
            },
        );
    }
    if let Some(error) = &flow.error {
        // Never render a jarring red error box on genuinely non-Git directories.
        let no_repos = context.shell.w6.git_multi.repos.is_empty()
            && context.view.branches.local().is_empty()
            && context.view.branches.remote().is_empty();
        if no_repos && error.message == tr("git-repo-unavailable") {
            return;
        }
        writer.container(
            node.child(30),
            context.styles.shell.dock.commit_footer,
            |w| {
                w.text_styled(node.child(31), context.styles.text.error, &error.message);
                w.container(node.child(32), context.styles.shell.frame.fit_row, |w| {
                    if error.retry.is_some() {
                        let retry_label = "Retry"; // I18N-ALLOW: pending shared FTL key
                        text_button(
                            w,
                            node.child(33),
                            context.styles.shell.controls.button_for(retry_label, true),
                            retry_label,
                            context.styles.text.white,
                            command_action(context, Command::RetryPendingPush),
                        );
                    }
                    let terminal_label = tr("common-panel-terminal");
                    text_button(
                        w,
                        node.child(34),
                        context
                            .styles
                            .shell
                            .controls
                            .button_for(&terminal_label, false),
                        &terminal_label,
                        context.styles.text.body,
                        command_action(context, Command::FocusTerminal),
                    );
                    let dismiss_label = tr("git-commit-close");
                    text_button(
                        w,
                        node.child(35),
                        context
                            .styles
                            .shell
                            .controls
                            .button_for(&dismiss_label, false),
                        &dismiss_label,
                        context.styles.text.body,
                        command_action(context, Command::DismissCommitPrompt),
                    );
                });
            },
        );
    }
}

/// Emits the three-choice smart-checkout prompt driven by preflight and dirty buffers.
fn emit_checkout_prompt(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    prompt: &crate::workbench_app::controller::git_commit::branch_ops::ui::CheckoutPromptUi,
) {
    let count = prompt.would_overwrite.len() + prompt.dirty_buffers.len();
    let title = tr_args(
        "git-branch-smart-checkout-title",
        &[
            ("branch", ArgValue::Str(&prompt.target_name)),
            ("count", ArgValue::Int(count as i64)),
        ],
    );
    let overwritten = format!("Overwrite: {}", prompt.would_overwrite.join(", ")); // I18N-ALLOW: pending shared FTL key
    let unsaved = format!("Unsaved: {}", prompt.dirty_buffers.join(", ")); // I18N-ALLOW: pending shared FTL key
    let cancel_label = tr("git-commit-cancel");
    let commit_label = "Commit First"; // I18N-ALLOW: pending shared FTL key
    let stash_label = tr("git-branch-smart-stash");
    writer.container(node, context.styles.shell.dock.commit_footer, |w| {
        w.text_styled(node.child(1), context.styles.text.title, &title);
        if !prompt.would_overwrite.is_empty() {
            w.text_styled(node.child(2), context.styles.text.warn, &overwritten);
        }
        if !prompt.dirty_buffers.is_empty() {
            w.text_styled(node.child(3), context.styles.text.warn, &unsaved);
        }
        if !prompt.git_detail.is_empty() {
            w.text_styled(node.child(4), context.styles.text.dim, &prompt.git_detail);
        }
        w.container(node.child(5), context.styles.shell.frame.fit_row, |w| {
            text_button(
                w,
                node.child(6),
                context.styles.shell.controls.button_for(commit_label, true),
                commit_label,
                context.styles.text.white,
                command_action(context, Command::CommitSelected),
            );
            if prompt.can_stash {
                text_button(
                    w,
                    node.child(7),
                    context
                        .styles
                        .shell
                        .controls
                        .button_for(&stash_label, false),
                    &stash_label,
                    context.styles.text.body,
                    command_action(context, Command::PromptStageDiskOnly),
                );
            }
            text_button(
                w,
                node.child(8),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&cancel_label, false),
                &cancel_label,
                context.styles.text.body,
                command_action(context, Command::CancelNewBranch),
            );
        });
    });
}
