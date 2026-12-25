// @author kongweiguang

//! Live Git Commit panel with icon-only grouping bar, tri-state tree, prompts, and push retry.

pub(crate) mod tree;

use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::common::{
    RenderContext, command_action, icon_button, icon_source_button, key, text_button,
};
use crate::icons::KodeIcon;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{CommitActionPrompt, CommitGroup};

/// Emits the icon-only grouping bar, tri-state change tree, prompts, banners, and commit footer.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/commit");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        emit_toolbar(writer, context, node.child(1));
        emit_banners(writer, context, node.child(5));
        writer.container(node.child(10), context.styles.shell.dock.body, |writer| {
            tree::emit_tree(writer, context, node.child(10));
        });
        emit_prompt(writer, context, node.child(15));
        emit_footer(writer, context, node.child(20));
    });
}

/// Emits icon-only grouping (`Status`/`Dir`/`Flat`), expand/collapse, and refresh actions.
fn emit_toolbar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let active_group = context.shell.commit_group;
    writer.container(node, context.styles.shell.dock.commit_bar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.topbar_group,
            |writer| {
                let items = [
                    (
                        KodeIcon::GroupByStatus.source(),
                        Command::GroupByStatus,
                        active_group == CommitGroup::Status,
                    ),
                    (
                        KodeIcon::GroupByDir.source(),
                        Command::GroupByDir,
                        active_group == CommitGroup::Directory,
                    ),
                    (
                        KodeIcon::ListFlat.source(),
                        Command::GroupByFlat,
                        active_group == CommitGroup::Flat,
                    ),
                ];
                for (index, (icon, command, active)) in items.into_iter().enumerate() {
                    let style = if active {
                        context.styles.text.accent
                    } else {
                        context.styles.text.muted
                    };
                    icon_source_button(
                        writer,
                        node.child(2 + index as u64),
                        context.styles.shell.controls.icon_button,
                        icon,
                        style,
                        command_action(context, command),
                    );
                }
            },
        );
        writer.container(
            node.child(10),
            context.styles.shell.frame.topbar_group,
            |writer| {
                for (index, (icon, command)) in [
                    (IconId::ExpandAll, Command::CommitExpandAll),
                    (IconId::CollapseAll, Command::CommitCollapseAll),
                    (IconId::Refresh, Command::CommitRefresh),
                ]
                .into_iter()
                .enumerate()
                {
                    icon_button(
                        writer,
                        node.child(11 + index as u64),
                        context.styles.shell.controls.icon_button,
                        icon,
                        context.styles.text.muted,
                        command_action(context, command),
                    );
                }
            },
        );
    });
}

/// Emits active push-retry, hook-modified warning, or diverged-update guidance banners.
fn emit_banners(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    if let Some(pending) = &context.shell.pending_push_retry {
        let short = pending.oid.get(..7).unwrap_or(pending.oid.as_str());
        let status = if pending.rejected {
            format!("推送被拒 {short}（未强推）")
        } else {
            format!("提交 {short} 待推送")
        };
        writer.container(
            node.child(1),
            context.styles.shell.dock.commit_footer,
            |writer| {
                writer.text_styled(node.child(2), context.styles.text.warn, &status);
                writer.text_styled(node.child(3), context.styles.text.dim, &pending.reason);
                writer.container(
                    node.child(4),
                    context.styles.shell.frame.fit_row,
                    |writer| {
                        let retry_label = "重试推送";
                        text_button(
                            writer,
                            node.child(5),
                            context.styles.shell.controls.button_for(retry_label, true),
                            retry_label,
                            context.styles.text.white,
                            command_action(context, Command::RetryPendingPush),
                        );
                        let close_label = "关闭";
                        text_button(
                            writer,
                            node.child(6),
                            context.styles.shell.controls.button_for(close_label, false),
                            close_label,
                            context.styles.text.body,
                            command_action(context, Command::DismissPushBanner),
                        );
                    },
                );
            },
        );
    }
    if let Some(warning) = &context.shell.commit_warning {
        writer.container(
            node.child(10),
            context.styles.shell.dock.commit_footer,
            |writer| {
                writer.text_styled(node.child(11), context.styles.text.warn, warning);
            },
        );
    }
    if let Some(update) = &context.shell.update_prompt {
        writer.container(
            node.child(20),
            context.styles.shell.dock.commit_footer,
            |writer| {
                writer.text_static(node.child(21), context.styles.text.warn, update.title);
                writer.text_styled(node.child(22), context.styles.text.dim, &update.message);
                let close_label = "关闭";
                text_button(
                    writer,
                    node.child(23),
                    context.styles.shell.controls.button_for(close_label, false),
                    close_label,
                    context.styles.text.body,
                    command_action(context, Command::DismissUpdatePrompt),
                );
            },
        );
    }
}

/// Emits inline confirmation choices for partially staged (`◩`) or dirty open editor files.
fn emit_prompt(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let Some(prompt) = &context.shell.commit_prompt else {
        return;
    };
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        match prompt {
            CommitActionPrompt::PartiallyStaged { path } => {
                emit_partial_prompt(writer, context, node, path);
            }
            CommitActionPrompt::DirtyOpenFile { path } => {
                emit_dirty_prompt(writer, context, node, path);
            }
        }
        prompt_button(
            writer,
            context,
            node.child(9),
            "取消",
            false,
            Command::DismissCommitPrompt,
        );
    });
}

/// Emits stage-remaining, unstage-all, and view-hunk choices for a partially staged file.
fn emit_partial_prompt(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
) {
    let title = format!("部分暂存: {path}");
    writer.text_styled(node.child(1), context.styles.text.body, &title);
    writer.container(
        node.child(2),
        context.styles.shell.frame.fit_row,
        |writer| {
            prompt_button(
                writer,
                context,
                node.child(3),
                "暂存剩余",
                true,
                Command::PromptStageRemaining,
            );
            prompt_button(
                writer,
                context,
                node.child(4),
                "取消全部暂存",
                false,
                Command::PromptUnstageAll,
            );
            prompt_button(
                writer,
                context,
                node.child(5),
                "查看 Hunk",
                false,
                Command::PromptViewHunk,
            );
        },
    );
}

/// Emits save-and-stage and disk-only choices for a dirty open editor file.
fn emit_dirty_prompt(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
) {
    let title = format!("文件有未保存修改: {path}");
    writer.text_styled(node.child(1), context.styles.text.warn, &title);
    writer.container(
        node.child(2),
        context.styles.shell.frame.fit_row,
        |writer| {
            prompt_button(
                writer,
                context,
                node.child(3),
                "保存并暂存",
                true,
                Command::PromptSaveAndStage,
            );
            prompt_button(
                writer,
                context,
                node.child(4),
                "仅暂存磁盘版本",
                false,
                Command::PromptStageDiskOnly,
            );
        },
    );
}

/// Emits one non-clipping prompt button sized with `ControlStyles::button_for`.
fn prompt_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    primary: bool,
    command: Command,
) {
    let text_style = if primary {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    text_button(
        writer,
        node,
        context.styles.shell.controls.button_for(label, primary),
        label,
        text_style,
        command_action(context, command),
    );
}

/// Emits the commit message input, `Amend` toggle, and non-clipping Commit/Push buttons.
fn emit_footer(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        writer.begin_container(node.child(1), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::FocusCommit));
        if context.shell.commit_message.is_empty() {
            writer.text_static(node.child(2), context.styles.text.dim, "提交信息…");
        } else {
            let msg = &context.shell.commit_message;
            let count = msg.chars().count();
            let display: String = if count > 1024 {
                format!("…{}", msg.chars().skip(count - 1023).collect::<String>())
            } else {
                msg.clone()
            };
            writer.text_styled(node.child(2), context.styles.text.body, &display);
        }
        writer.end();

        writer.begin_container(node.child(3), context.styles.shell.frame.fit_row);
        writer.on_click(command_action(context, Command::ToggleAmend));
        let amend_glyph = if context.shell.commit_amend {
            "☑"
        } else {
            "☐"
        };
        let amend_style = if context.shell.commit_amend {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        };
        writer.text_static(node.child(4), amend_style, amend_glyph);
        writer.text_static(node.child(5), context.styles.text.body, " Amend");
        writer.end();

        writer.container(
            node.child(6),
            context.styles.shell.frame.fit_row,
            |writer| {
                let commit_label = "提交";
                text_button(
                    writer,
                    node.child(7),
                    context.styles.shell.controls.button_for(commit_label, true),
                    commit_label,
                    context.styles.text.white,
                    command_action(context, Command::CommitSelected),
                );
                let push_label = "提交并推送";
                text_button(
                    writer,
                    node.child(8),
                    context.styles.shell.controls.button_for(push_label, false),
                    push_label,
                    context.styles.text.body,
                    command_action(context, Command::CommitAndPush),
                );
            },
        );
    });
}
