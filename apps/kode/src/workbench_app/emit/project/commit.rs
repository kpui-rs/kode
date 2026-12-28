// @author kongweiguang

//! Live Git Commit panel with icon-only grouping bar, tri-state tree, prompts, and push retry.

pub(crate) mod actions;
pub(crate) mod actions_ops;
pub(crate) mod composer;
pub(crate) mod drawers;
pub(crate) mod stash_history;
pub(crate) mod tree;

#[cfg(test)]
mod tests_b9;
#[cfg(test)]
mod tests_wp_e2;
#[cfg(test)]
mod tests_wp_e2_ops;

use self::actions::CommitE2Msg;

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::common::{
    RenderContext, command_action, icon_button_a11y, icon_source_button_a11y, key, text_button,
};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{CommitActionPrompt, CommitGroup};
use kode_core::i18n::ArgValue;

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
        let staged_count = staged_commit_count(&context.view.commit_entries);
        composer::emit_composer(writer, context, node.child(20), staged_count);
    });
}

/// Counts changed paths that currently carry staged content (fully or partially).
///
/// This mirrors `GitPanel::staged_entry_count` so the `Commit (N)` button label never
/// over-counts purely unstaged or untracked rows (E0-014).
pub(crate) fn staged_commit_count(entries: &[kode_git::ChangeTreeEntry]) -> usize {
    entries
        .iter()
        .filter(|entry| entry.has_staged_changes())
        .count()
}

/// Emits icon-only grouping (`Status`/`Dir`/`Flat`), expand/collapse, and refresh actions.
#[allow(clippy::too_many_lines, reason = "Single flat toolbar layout table")]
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
                        tr("git-commit-group-by-status"),
                    ),
                    (
                        KodeIcon::GroupByDir.source(),
                        Command::GroupByDir,
                        active_group == CommitGroup::Directory,
                        tr("git-commit-group-by-dir"),
                    ),
                    (
                        KodeIcon::ListFlat.source(),
                        Command::GroupByFlat,
                        active_group == CommitGroup::Flat,
                        tr("git-commit-group-by-flat"),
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
                        (SemanticRole::ToggleButton, &label),
                    );
                }
            },
        );
        writer.container(
            node.child(10),
            context.styles.shell.frame.topbar_group,
            |writer| {
                for (index, (icon, command, label)) in [
                    (
                        KodeIcon::ExpandAll,
                        Command::CommitExpandAll,
                        tr("git-commit-expand-all"),
                    ),
                    (
                        KodeIcon::CollapseAll,
                        Command::CommitCollapseAll,
                        tr("git-commit-collapse-all"),
                    ),
                    (
                        KodeIcon::Refresh,
                        Command::CommitRefresh,
                        tr("git-commit-refresh"),
                    ),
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
                        (SemanticRole::Button, &label),
                    );
                }
                emit_toolbar_git_ops(writer, context, node);
            },
        );
    });
}

/// Emits Pull, Push, Fetch, and Inline Blame icon buttons inside the Commit toolbar.
fn emit_toolbar_git_ops(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let blame_fg = if context.shell.w6.blame_visible {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    icon_button_a11y(
        writer,
        node.child(15),
        context.styles.shell.controls.icon_button,
        KodeIcon::ArrowDown,
        context.styles.text.muted,
        command_action(context, Command::UpdateProject),
        (SemanticRole::Button, &tr("git-branch-pull")),
    );
    icon_button_a11y(
        writer,
        node.child(16),
        context.styles.shell.controls.icon_button,
        KodeIcon::ArrowUp,
        context.styles.text.muted,
        context
            .routes
            .commit_e2
            .bind(CommitE2Msg::OpenPushPreview.encode()),
        (SemanticRole::Button, &tr("git-branch-push")),
    );
    icon_button_a11y(
        writer,
        node.child(17),
        context.styles.shell.controls.icon_button,
        KodeIcon::ArrowRight,
        context.styles.text.muted,
        super::super::common::g3_action(
            context,
            crate::workbench_app::messages::G3Command::GitLogFetch,
        ),
        (SemanticRole::Button, &tr("git-branch-fetch")),
    );
    icon_button_a11y(
        writer,
        node.child(18),
        context.styles.shell.controls.icon_button,
        KodeIcon::Info,
        blame_fg,
        context
            .routes
            .commit_e2
            .bind(CommitE2Msg::ToggleBlame.encode()),
        (SemanticRole::ToggleButton, &tr("git-toolbar-blame")),
    );
}

/// Emits active push-retry, hook-modified warning, or diverged-update guidance banners.
fn emit_banners(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    if let Some(pending) = &context.shell.pending_push_retry {
        let short = pending.oid.get(..7).unwrap_or(pending.oid.as_str());
        let status = if pending.rejected {
            tr_args(
                "git-commit-push-rejected-short",
                &[("short", ArgValue::Str(short))],
            )
        } else {
            tr_args(
                "git-commit-pending-push",
                &[("short", ArgValue::Str(short))],
            )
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
                        let retry_label = tr("git-commit-retry-push");
                        text_button(
                            writer,
                            node.child(5),
                            context.styles.shell.controls.button_for(&retry_label, true),
                            &retry_label,
                            context.styles.text.white,
                            command_action(context, Command::RetryPendingPush),
                        );
                        let close_label = tr("git-commit-close");
                        text_button(
                            writer,
                            node.child(6),
                            context
                                .styles
                                .shell
                                .controls
                                .button_for(&close_label, false),
                            &close_label,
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
        let title = tr(update.title);
        writer.text_styled(node.child(1), context.styles.text.warn, &title);
        writer.text_styled(node.child(2), context.styles.text.dim, &update.message);
        writer.container(
            node.child(3),
            context.styles.shell.frame.fit_row,
            |writer| {
                for (idx, (label, primary, msg)) in [
                    (
                        tr("git-commit-diverged-rebase"),
                        true,
                        CommitE2Msg::DivergedRebase,
                    ),
                    (
                        tr("git-commit-diverged-merge"),
                        false,
                        CommitE2Msg::DivergedMerge,
                    ),
                    (
                        tr("git-commit-diverged-force"),
                        false,
                        CommitE2Msg::DivergedForceConfirm,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    text_button(
                        writer,
                        node.child(4 + idx as u64),
                        context.styles.shell.controls.button_for(&label, primary),
                        &label,
                        if primary {
                            context.styles.text.white
                        } else {
                            context.styles.text.body
                        },
                        context.routes.commit_e2.bind(msg.encode()),
                    );
                }
                let cancel_label = tr("git-commit-cancel");
                text_button(
                    writer,
                    node.child(7),
                    context
                        .styles
                        .shell
                        .controls
                        .button_for(&cancel_label, false),
                    &cancel_label,
                    context.styles.text.body,
                    command_action(context, Command::DismissUpdatePrompt),
                );
            },
        );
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
        let cancel_label = tr("git-commit-cancel");
        prompt_button(
            writer,
            context,
            node.child(9),
            &cancel_label,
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
    let title = tr_args("git-commit-partial-title", &[("path", ArgValue::Str(path))]);
    let staged_only = tr("git-commit-staged-only");
    let switch_staging = tr("git-commit-switch-staging");
    let stage_rem = tr("git-commit-stage-remaining");
    let unstage_all = tr("git-commit-unstage-all");
    let view_hunk = tr("git-commit-view-hunk");
    writer.text_styled(node.child(1), context.styles.text.body, &title);
    writer.container(
        node.child(2),
        context.styles.shell.frame.fit_row,
        |writer| {
            let e2 = &context.routes.commit_e2;
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for(&staged_only, true),
                &staged_only,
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
                    .button_for(&switch_staging, false),
                &switch_staging,
                context.styles.text.body,
                e2.bind(CommitE2Msg::SwitchToStagingAndCommit.encode()),
            );
            prompt_button(
                writer,
                context,
                node.child(5),
                &stage_rem,
                false,
                Command::PromptStageRemaining,
            );
            prompt_button(
                writer,
                context,
                node.child(6),
                &unstage_all,
                false,
                Command::PromptUnstageAll,
            );
            prompt_button(
                writer,
                context,
                node.child(7),
                &view_hunk,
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
    let title = tr_args("git-commit-dirty-title", &[("path", ArgValue::Str(path))]);
    let save_stage = tr("git-commit-save-and-stage");
    let disk_only = tr("git-commit-stage-disk-only");
    writer.text_styled(node.child(1), context.styles.text.warn, &title);
    writer.container(
        node.child(2),
        context.styles.shell.frame.fit_row,
        |writer| {
            prompt_button(
                writer,
                context,
                node.child(3),
                &save_stage,
                true,
                Command::PromptSaveAndStage,
            );
            prompt_button(
                writer,
                context,
                node.child(4),
                &disk_only,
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
