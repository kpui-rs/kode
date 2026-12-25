// @author kongweiguang

//! Topbar Branch popup with filter input, update/commit/push actions, inline new branch, and badges.

use kode_git::BranchEntry;
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, spacer, text_button};
use crate::workbench_app::messages::Command;

/// Emits the complete interactive Branch popup inside the shared popup menu surface.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    emit_header(writer, context, menu.child(1));
    emit_filter_input(writer, context, menu.child(2));
    emit_quick_actions(writer, context, menu.child(3));
    emit_new_branch_section(writer, context, menu.child(20));
    emit_branch_list(writer, context, menu.child(40));
}

/// Emits the active branch / detached `HEAD` and ongoing op-state header.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let branches = &context.view.branches;
    let title = if let Some(current) = branches.current_branch() {
        current.to_owned()
    } else if let Some(oid) = branches.detached_head_oid() {
        format_detached_head(oid.as_str())
    } else {
        context.view.branch.clone()
    };
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &title);
        if !context.view.repo_op_state.is_normal() {
            let op_label = context.view.repo_op_state.label();
            writer.text_static(node.child(2), context.styles.text.warn, op_label);
        }
    });
}

/// Emits the clickable branch filter input box.
fn emit_filter_input(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.dock.input);
    writer.on_click(command_action(context, Command::FocusBranchFilter));
    writer.icon(node.child(1), IconId::Search, context.styles.text.muted);
    if context.shell.branch_filter.is_empty() {
        writer.text_static(node.child(2), context.styles.text.dim, "筛选分支…");
    } else {
        writer.text_styled(
            node.child(2),
            context.styles.text.body,
            &context.shell.branch_filter,
        );
    }
    writer.end();
}

/// Emits update, commit, push, and Git Log quick actions with keyboard shortcut hints.
fn emit_quick_actions(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let actions = [
        (
            KodeIcon::GitPull.source(),
            "更新项目",
            "Ctrl+T",
            Command::UpdateProject,
        ),
        (
            KodeIcon::GitCommit.source(),
            "提交",
            "Ctrl+K",
            Command::OpenCommit,
        ),
        (
            KodeIcon::GitPush.source(),
            "推送",
            "Ctrl+Shift+K",
            Command::PushCurrentBranch,
        ),
        (
            KodeIcon::GitBranch.source(),
            "打开 Git 日志",
            "",
            Command::OpenGitLog,
        ),
    ];
    for (index, (icon, label, shortcut, command)) in actions.into_iter().enumerate() {
        let row = node.child(index as u64);
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        writer.on_click(command_action(context, command));
        writer.icon_source(row.child(1), icon, context.styles.text.muted);
        writer.text_static(row.child(2), context.styles.text.body, label);
        if !shortcut.is_empty() {
            spacer(writer, context, row.child(3));
            writer.text_static(row.child(4), context.styles.text.dim, shortcut);
        }
        writer.end();
    }
}

/// Emits the inline new-branch trigger row and creation form when expanded.
fn emit_new_branch_section(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let toggle = node.child(1);
    writer.begin_container(toggle, context.styles.shell.controls.menu_item);
    writer.on_click(command_action(context, Command::ToggleNewBranchInput));
    writer.icon(toggle.child(1), IconId::Plus, context.styles.text.accent);
    writer.text_static(toggle.child(2), context.styles.text.body, "新建分支");
    writer.end();

    if !context.shell.new_branch_open {
        return;
    }
    let form = node.child(2);
    writer.container(form, context.styles.shell.dock.commit_footer, |writer| {
        if let Some((_, short_oid)) = context.shell.w6.pending_branch_base.as_ref() {
            let base_label = format!("基于提交 {short_oid}");
            writer.text_styled(form.child(10), context.styles.text.accent, &base_label);
        }
        writer.begin_container(form.child(1), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::Noop));
        if context.shell.new_branch_name.is_empty() {
            writer.text_static(form.child(2), context.styles.text.dim, "例如: feature/foo");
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
        let glyph = if context.shell.new_branch_checkout {
            "☑"
        } else {
            "☐"
        };
        writer.text_static(form.child(4), context.styles.text.accent, glyph);
        writer.text_static(form.child(5), context.styles.text.body, "创建后切换");
        writer.end();

        if let Some(error) = &context.shell.new_branch_error {
            writer.text_styled(form.child(6), context.styles.text.error, error);
        }

        writer.container(
            form.child(7),
            context.styles.shell.frame.fit_row,
            |writer| {
                let create = "创建";
                text_button(
                    writer,
                    form.child(8),
                    context.styles.shell.controls.button_for(create, true),
                    create,
                    context.styles.text.white,
                    command_action(context, Command::ConfirmNewBranch),
                );
                let cancel = "取消";
                text_button(
                    writer,
                    form.child(9),
                    context.styles.shell.controls.button_for(cancel, false),
                    cancel,
                    context.styles.text.body,
                    command_action(context, Command::CancelNewBranch),
                );
            },
        );
    });
}

/// Emits filtered local and remote branch rows with current, ahead/behind, and worktree badges.
fn emit_branch_list(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let filter = context.shell.branch_filter.trim().to_ascii_lowercase();
    let local: Vec<&BranchEntry> = context
        .view
        .branches
        .local()
        .iter()
        .filter(|b| matches_filter(b, &filter))
        .take(24)
        .collect();
    let remote: Vec<&BranchEntry> = context
        .view
        .branches
        .remote()
        .iter()
        .filter(|b| matches_filter(b, &filter))
        .take(24)
        .collect();

    if !local.is_empty() {
        writer.text_static(node.child(1), context.styles.text.dim, "本地分支");
        for (index, branch) in local.into_iter().enumerate() {
            emit_branch_row(writer, context, node.child(10 + index as u64), branch, true);
        }
    }
    if !remote.is_empty() {
        writer.text_static(node.child(100), context.styles.text.dim, "远程分支");
        for (index, branch) in remote.into_iter().enumerate() {
            emit_branch_row(
                writer,
                context,
                node.child(110 + index as u64),
                branch,
                false,
            );
        }
    }
    if context.view.branches.local().is_empty() && context.view.branches.remote().is_empty() {
        writer.text_static(node.child(200), context.styles.text.dim, "无可用分支");
    }
}

/// Returns whether a branch matches the case-insensitive search filter.
fn matches_filter(branch: &BranchEntry, filter: &str) -> bool {
    filter.is_empty() || branch.name().to_ascii_lowercase().contains(filter)
}

/// Emits one clickable branch row with current marker, ahead/behind counts, and worktree badge.
fn emit_branch_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    is_local: bool,
) {
    let ref_id = context.intern(branch.full_ref());
    let name_style = if branch.is_current() {
        context.styles.text.accent
    } else if branch.occupied_by_other_worktree() {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    if !branch.is_current() {
        writer.on_click(context.routes.checkout_branch.bind(ref_id));
    }
    let has_sync = branch.ahead() > 0 || branch.behind() > 0;
    let has_wt = branch.occupied_by_other_worktree();
    let show_local_ops = is_local && !branch.is_current() && !has_wt;
    let max_name_chars = match (has_sync, has_wt, show_local_ops) {
        (_, _, true) => 16,
        (true, true, false) => 16,
        (true, false, false) | (false, true, false) => 22,
        (false, false, false) => 30,
    };
    let display_name = truncate_branch_name(branch.name(), max_name_chars);
    let marker = if branch.is_current() { "●" } else { " " };
    writer.text_static(row.child(1), name_style, marker);
    writer.text_styled(row.child(2), name_style, &display_name);
    if has_sync || has_wt || show_local_ops {
        spacer(writer, context, row.child(3));
    }
    if has_sync {
        let sync = format!("↑{} ↓{}", branch.ahead(), branch.behind());
        writer.text_styled(row.child(4), context.styles.text.muted, &sync);
    }
    if has_wt {
        writer.text_static(row.child(5), context.styles.text.warn, "WT");
    }
    if show_local_ops {
        super::super::common::icon_source_button(
            writer,
            row.child(6),
            context.styles.shell.git_diff.diff_icon_btn,
            KodeIcon::GitPull.source(),
            context.styles.text.muted,
            context.routes.extra_w9.branch_merge.bind(ref_id),
        );
        super::super::common::icon_button(
            writer,
            row.child(7),
            context.styles.shell.git_diff.diff_icon_btn,
            IconId::Trash,
            context.styles.text.muted,
            context.routes.extra_w9.branch_delete.bind(ref_id),
        );
    }
    writer.end();
}

/// Formats a detached `HEAD` label in localized Chinese with a 7-character short OID.
fn format_detached_head(oid: &str) -> String {
    let short = oid.get(..7).unwrap_or(oid);
    format!("游离 HEAD @ {short}")
}

/// Truncates a long branch name cleanly at Unicode character boundaries to prevent badge overlap.
fn truncate_branch_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_detached_head_and_truncates_long_branch_names() {
        assert_eq!(
            format_detached_head("abcdef1234567890"),
            "游离 HEAD @ abcdef1"
        );
        assert_eq!(truncate_branch_name("main", 16), "main");
        assert_eq!(
            truncate_branch_name("feature/very-long-branch-name-here", 16),
            "feature/very-lo…"
        );
    }
}
