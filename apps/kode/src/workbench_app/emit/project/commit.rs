// @author kongweiguang

//! Live 1:1 Git Commit panel with compact 28px toolbar, hierarchical multi-repo tree, and tall composer.

pub(crate) mod actions;
pub(crate) mod actions_ops;
mod actions_ops_w21;
pub(crate) mod composer;
pub(crate) mod drawers;
mod file_actions;
pub(crate) mod menus;
mod multi_repo_actions;
mod multi_repo_tree;
pub(crate) mod repo_palette;
pub(crate) mod stash_history;
pub(crate) mod tree;
mod tree_rows;
mod w22_menus;
pub(crate) mod widgets;

#[cfg(test)]
mod tests_b9;
#[cfg(test)]
mod tests_w6_commit_panel;
#[cfg(test)]
mod tests_w22_commit_caps;
#[cfg(test)]
mod tests_wp_e2;
#[cfg(test)]
mod tests_wp_e2_ops;
#[cfg(test)]
mod tests_w9_interactive;
#[cfg(test)]
mod tests_w43_commit_ux;

use self::actions::CommitE2Msg;
use self::menus::CommitMenuKind;
use self::repo_palette::{emit_hairline_divider, emit_toolbar_v_divider, shelve_icon_commands};
use self::widgets::{FIXED_ICON_PX, apply_fixed_size, emit_rollback_button};

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use super::super::common::{
    RenderContext, command_action, icon_button_a11y, key, text_button,
};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::CommitActionPrompt;
use kode_core::i18n::ArgValue;

/// Emits the 1:1 Commit toolbar, hierarchical changes tree, discard banner, and tall composer.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/commit");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        emit_toolbar(writer, context, node.child(1));
        emit_hairline_divider(writer, context, node.child(2));
        emit_banners(writer, context, node.child(5));
        writer.container(node.child(10), context.styles.shell.dock.body, |writer| {
            tree::emit_tree(writer, context, node.child(10));
        });
        emit_prompt(writer, context, node.child(15));
        drawers::emit_discard_confirm_if_pending(writer, context, node.child(18));
        drawers::emit_stash_banners_if_pending(writer, context, node.child(25));
        emit_hairline_divider(writer, context, node.child(19));
        let staged_count = staged_commit_count(&context.view.commit_entries);
        composer::emit_composer(writer, context, node.child(20), staged_count);
        // Emit floating menus last so they paint over the tree and composer without shifting them.
        menus::emit_toolbar_menu(writer, context, node.child(3));
        menus::emit_context_menu(writer, context, node.child(12));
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

/// Emits the compact 28px Commit toolbar matching the 1:1 reference layout:
/// `[Refresh] [Rollback] [Jump to Source] [Shelve] [Show Diff] | [Group By] [Expand All] [Collapse All]`.
fn emit_toolbar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let e2 = &context.routes.commit_e2;
    let group_open = context.shell.commit_drawers.active_menu == CommitMenuKind::GroupBy;
    let has_changes = !context.view.commit_entries.is_empty();
    let btn_style = context.styles.shell.controls.icon_button;
    let muted = context.styles.text.muted;
    let group_fg = if group_open { context.styles.text.accent } else { muted };
    let colors = context.shell.theme.colors();
    writer.begin_container(node, context.styles.shell.dock.commit_bar);
    if let Ok(ov) = LayoutOverride::new_checked(0.0, 28.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
        writer.set_layout_override(ov);
    }
    writer.container(node.child(1), context.styles.shell.frame.topbar_group, |writer| {
        icon_button_a11y(writer, node.child(2), btn_style, KodeIcon::Refresh, muted, command_action(context, Command::CommitRefresh), (SemanticRole::Button, &tr("git-commit-refresh")));
        emit_rollback_button(writer, context, node.child(3), has_changes, e2.bind(CommitE2Msg::RollbackSelected.encode()), &tr("git-tree-discard"));
        icon_button_a11y(writer, node.child(4), btn_style, KodeIcon::GoToDef, muted, e2.bind(CommitE2Msg::OpenSelectedSource.encode()), (SemanticRole::Button, &tr("git-commit-jump-to-source-a11y")));
        emit_shelve_button(writer, context, node.child(5), colors.text_muted, e2.bind(CommitE2Msg::StashSave.encode()), &tr("git-stash-save"));
        icon_button_a11y(writer, node.child(6), btn_style, KodeIcon::Preview, muted, e2.bind(CommitE2Msg::OpenSelectedDiff.encode()), (SemanticRole::Button, &tr("git-diff-title")));
        emit_toolbar_v_divider(writer, context, node.child(7));
        icon_button_a11y(writer, node.child(8), btn_style, KodeIcon::Locate, group_fg, e2.bind(CommitE2Msg::ToggleGroupMenu.encode()), (SemanticRole::ToggleButton, &tr("git-commit-group-by-status")));
        icon_button_a11y(writer, node.child(9), btn_style, KodeIcon::ExpandAll, muted, command_action(context, Command::CommitExpandAll), (SemanticRole::Button, &tr("git-commit-expand-all")));
        icon_button_a11y(writer, node.child(10), btn_style, KodeIcon::CollapseAll, muted, command_action(context, Command::CommitCollapseAll), (SemanticRole::Button, &tr("git-commit-collapse-all")));
    });
    writer.end();
}

/// Emits the Shelve/Stash tray-down icon button matching the reference Commit toolbar.
fn emit_shelve_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    color: kpui::types::Color,
    action: kpui::prelude::BoundAction,
    a11y_label: &str,
) {
    writer.begin_container(node, context.styles.shell.controls.icon_button);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, a11y_label);
    writer.canvas(node.child(1), context.styles.shell.frame.topbar_group, shelve_icon_commands(color));
    apply_fixed_size(writer, FIXED_ICON_PX, FIXED_ICON_PX);
    writer.end();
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
                writer.container(node.child(3), context.styles.shell.frame.fit_row, |writer| {
                    writer.text_styled(
                        node.child(7),
                        context.styles.text.dim_ellipsis,
                        &pending.reason,
                    );
                });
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
        writer.container(node.child(2), context.styles.shell.frame.fit_row, |writer| {
            writer.text_styled(
                node.child(8),
                context.styles.text.dim_ellipsis,
                &update.message,
            );
        });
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
