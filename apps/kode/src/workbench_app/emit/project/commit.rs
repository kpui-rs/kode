// @author kongweiguang

//! Live Git Commit panel with icon-only grouping bar, tri-state tree, prompts, and push retry.

pub(crate) mod actions;
pub(crate) mod actions_ops;
pub(crate) mod composer;
pub(crate) mod drawers;
pub(crate) mod tree;

#[cfg(test)]
mod tests_wp_e2;
#[cfg(test)]
mod tests_wp_e2_ops;

use self::actions::CommitE2Msg;

use kpui::prelude::{IconId, NodeKey, SemanticRole, SlotWriter};

use super::super::common::{
    RenderContext, command_action, icon_button_a11y, icon_source_button_a11y, key, text_button,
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
        drawers::emit_drawers(writer, context, node.child(18));
        composer::emit_composer(writer, context, node.child(20), context.view.commit_entries.len());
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
                        "按状态分组",
                    ),
                    (
                        KodeIcon::GroupByDir.source(),
                        Command::GroupByDir,
                        active_group == CommitGroup::Directory,
                        "按目录分组",
                    ),
                    (
                        KodeIcon::ListFlat.source(),
                        Command::GroupByFlat,
                        active_group == CommitGroup::Flat,
                        "平铺列表",
                    ),
                ];
                for (index, (icon, command, active, label)) in items.into_iter().enumerate() {
                    let style = if active {
                        context.styles.text.accent
                    } else {
                        context.styles.text.muted
                    };
                    icon_source_button_a11y(
                        writer,
                        node.child(2 + index as u64),
                        context.styles.shell.controls.icon_button,
                        icon,
                        style,
                        command_action(context, command),
                        (SemanticRole::ToggleButton, label),
                    );
                }
            },
        );
        writer.container(
            node.child(10),
            context.styles.shell.frame.topbar_group,
            |writer| {
                for (index, (icon, command, label)) in [
                    (IconId::ExpandAll, Command::CommitExpandAll, "全部展开"),
                    (IconId::CollapseAll, Command::CommitCollapseAll, "全部折叠"),
                    (IconId::Refresh, Command::CommitRefresh, "刷新更改"),
                ]
                .into_iter()
                .enumerate()
                {
                    icon_button_a11y(
                        writer,
                        node.child(11 + index as u64),
                        context.styles.shell.controls.icon_button,
                        icon,
                        context.styles.text.muted,
                        command_action(context, command),
                        (SemanticRole::Button, label),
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
        emit_update_banner(writer, context, node.child(20), update);
    }
}

/// Emits the Diverged / Update guidance banner with real Rebase, Merge, Force?, and Cancel actions.
fn emit_update_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    update: &crate::workbench_app::shell_state::UpdatePromptState,
) {
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        let title = crate::workbench_app::i18n::tr(update.title);
        writer.text_styled(node.child(1), context.styles.text.warn, &title);
        writer.text_styled(node.child(2), context.styles.text.dim, &update.message);
        writer.container(node.child(3), context.styles.shell.frame.fit_row, |writer| {
            for (idx, (label, primary, msg)) in [
                ("变基", true, CommitE2Msg::DivergedRebase),
                ("合并", false, CommitE2Msg::DivergedMerge),
                ("强推?", false, CommitE2Msg::DivergedForceConfirm),
            ]
            .into_iter()
            .enumerate()
            {
                text_button(
                    writer,
                    node.child(4 + idx as u64),
                    context.styles.shell.controls.button_for(label, primary),
                    label,
                    if primary {
                        context.styles.text.white
                    } else {
                        context.styles.text.body
                    },
                    context.routes.commit_e2.bind(msg.encode()),
                );
            }
            text_button(
                writer,
                node.child(7),
                context.styles.shell.controls.button_for("取消", false),
                "取消",
                context.styles.text.body,
                command_action(context, Command::DismissUpdatePrompt),
            );
        });
    });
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
            let e2 = &context.routes.commit_e2;
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for("仅提交已暂存", true),
                "仅提交已暂存",
                context.styles.text.white,
                e2.bind(CommitE2Msg::CommitStagedOnly.encode()),
            );
            text_button(
                writer,
                node.child(4),
                context
                    .styles
                    .shell
                    .controls
                    .button_for("切换至 Staging 并提交", false),
                "切换至 Staging 并提交",
                context.styles.text.body,
                e2.bind(CommitE2Msg::SwitchToStagingAndCommit.encode()),
            );
            prompt_button(
                writer,
                context,
                node.child(5),
                "暂存剩余",
                false,
                Command::PromptStageRemaining,
            );
            prompt_button(
                writer,
                context,
                node.child(6),
                "取消全部暂存",
                false,
                Command::PromptUnstageAll,
            );
            prompt_button(
                writer,
                context,
                node.child(7),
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


