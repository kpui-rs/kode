// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-repository grouping and calm non-Git empty state for the IDEA Commit panel.

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_multi_repo::RepoCommitGroupUi;
use crate::workbench_app::emit::common::{RenderContext, spacer, text_button};

use super::actions::CommitE2Msg;
use super::tree_rows::emit_file_row;
use super::widgets::{FIXED_ICON_PX, emit_fixed_icon};

/// Emits a calm muted empty state when a workspace has zero Git repositories.
pub(super) fn emit_no_repos_commit_state(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    let message = if multi.scanning {
        "Scanning repositories..."
    } else if multi.initializing {
        "Initializing repository..."
    } else {
        "No Git repositories found"
    };
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_static(node.child(1), context.styles.text.muted, message);
        if !multi.scanning && !multi.initializing {
            let init_label = "Initialize Repository";
            writer.container(node.child(2), context.styles.shell.frame.fit_row, |writer| {
                text_button(
                    writer,
                    node.child(3),
                    context.styles.shell.controls.button_for(init_label, false),
                    init_label,
                    context.styles.text.body,
                    context
                        .routes
                        .commit_e2
                        .bind(CommitE2Msg::InitWorkspaceRepo.encode()),
                );
            });
        }
    });
}

/// Emits changed and unversioned files grouped by repository when multiple repos are present.
pub(super) fn emit_multi_repo_commit_groups(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    let any_changes = multi.commit_groups.iter().any(|g| !g.entries.is_empty());
    if !any_changes {
        let label = "No changes across repositories";
        writer.text_static(node.child(1), context.styles.text.dim, label);
    }
    for group in &multi.commit_groups {
        let collapsed = multi.collapsed_commit_repos.contains(&group.repo_index);
        let group_node = node.child(100 + (group.repo_index as u64) * 1_000);
        emit_repo_group_header(writer, context, group_node, group, collapsed);
        if !collapsed {
            if group.entries.is_empty() {
                let clean = group_node.child(50);
                writer.container(clean, context.styles.shell.dock.tree_row, |writer| {
                    writer.text_static(clean.child(1), context.styles.text.dim, "  Clean");
                });
            } else {
                let is_active = multi.active_index == Some(group.repo_index);
                for (idx, entry) in group.entries.iter().take(64).enumerate() {
                    let row = group_node.child(100 + idx as u64);
                    if is_active {
                        emit_file_row(writer, context, row, entry, entry.path(), true);
                    } else {
                        // Clicking a file in a non-active repo activates that repo first so
                        // stage/diff actions can never target the wrong repository.
                        emit_inactive_repo_file_row(writer, context, row, entry, group.repo_index);
                    }
                }
            }
        }
    }
}

fn emit_repo_group_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    group: &RepoCommitGroupUi,
    collapsed: bool,
) {
    let badge_styles = &context.styles.shell.project_badges;
    let badge = &badge_styles[usize::from(group.color_slot) % badge_styles.len()];
    let chevron = if collapsed {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    let e2 = &context.routes.commit_e2;
    let header_title = format!("{} ({})", group.repo_name, group.entries.len());
    writer.begin_container(row, context.styles.shell.dock.tree_row);
    writer.on_click(
        e2.bind(CommitE2Msg::ToggleCommitRepoCollapse(group.repo_index as u64).encode()),
    );
    writer.a11y(SemanticRole::Button, &header_title);
    emit_fixed_icon(
        writer,
        context,
        row.child(1),
        chevron.source(),
        context.styles.text.muted,
        FIXED_ICON_PX,
    );
    let swatch = row.child(2);
    writer.begin_container(swatch, badge.container);
    if let Ok(over) = LayoutOverride::new_checked(
        10.0,
        10.0,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
    writer.end();
    writer.text_styled(row.child(3), context.styles.text.body, &header_title);
    spacer(writer, context, row.child(4));
    if !group.branch.is_empty() {
        writer.text_styled(row.child(5), context.styles.text.dim, &group.branch);
    }
    writer.end();
}

fn emit_inactive_repo_file_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &kode_git::ChangeTreeEntry,
    repo_index: usize,
) {
    let e2 = &context.routes.commit_e2;
    let (_, file_name) = super::widgets::split_parent_and_name(entry.path());
    writer.begin_container(row, context.styles.shell.dock.tree_row);
    writer.on_click(e2.bind(CommitE2Msg::SwitchGitRepo(repo_index as u64).encode()));
    writer.a11y(SemanticRole::TreeItem, entry.path());
    let pad = row.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    if let Ok(over) = LayoutOverride::new_checked(20.0, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(over);
    }
    writer.end();
    writer.text_styled(row.child(2), context.styles.text.muted, file_name);
    spacer(writer, context, row.child(3));
    writer.text_static(row.child(4), context.styles.text.dim, entry.badge());
    writer.end();
}
