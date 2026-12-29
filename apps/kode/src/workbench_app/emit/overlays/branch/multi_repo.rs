// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style multi-repository section and calm non-Git empty state for the Branch Popup.

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::BRANCH_ROW_HEIGHT_PX;
use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
use crate::workbench_app::emit::common::{RenderContext, spacer, text_button};
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
use crate::workbench_app::i18n::tr;

use super::actions_view::emit_separator;
use super::apply_row_height;

/// Emits the IDEA multi-repo list (`kpui`, `kode`, `kpui-docs`, ...) with expandable branches.
pub(super) fn emit_multi_repo_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    if !multi.is_multi_repo() {
        return;
    }
    let query = context.shell.branch_filter.trim().to_lowercase();
    emit_separator(writer, context, node.child(0));
    let mut emitted = 0_u64;
    for repo in &multi.repos {
        if !query.is_empty()
            && !repo.name.to_lowercase().contains(&query)
            && !repo.branch.to_lowercase().contains(&query)
            && !repo.branches.iter().any(|b| b.to_lowercase().contains(&query))
        {
            continue;
        }
        emit_repo_row(writer, context, node.child(10 + emitted * 100), repo);
        emitted = emitted.saturating_add(1);
    }
    if !multi.common_local_branches.is_empty() && query.is_empty() {
        emit_common_branches_section(writer, context, node.child(9_000), &multi.common_local_branches);
    }
}

fn emit_repo_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    repo: &GitRepoUiEntry,
) {
    let badge_styles = &context.styles.shell.project_badges;
    let badge = &badge_styles[usize::from(repo.color_slot) % badge_styles.len()];
    let e2 = &context.routes.commit_e2;
    let row_style = if repo.is_active {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.controls.menu_item
    };
    writer.begin_container(row, row_style);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    writer.a11y(SemanticRole::ListItem, &repo.name);

    // Keep row activation and expand chevron as sibling click targets (never nested).
    let main_target = row.child(6);
    writer.begin_container(main_target, context.styles.shell.frame.topbar_group);
    writer.on_click(e2.bind(CommitE2Msg::SwitchGitRepo(repo.index as u64).encode()));
    let swatch = main_target.child(1);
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

    let name_style = if repo.is_active {
        context.styles.text.title
    } else {
        context.styles.text.body
    };
    writer.text_styled(main_target.child(2), name_style, &repo.name);
    spacer(writer, context, main_target.child(3));
    let branch_text = if repo.branch.is_empty() {
        "detached"
    } else {
        repo.branch.as_str()
    };
    writer.text_styled(main_target.child(4), context.styles.text.dim, branch_text);
    writer.end();

    let toggle = row.child(5);
    writer.begin_container(toggle, context.styles.shell.controls.icon_button);
    writer.on_click(e2.bind(CommitE2Msg::ToggleBranchRepoExpand(repo.index as u64).encode()));
    let chevron = if repo.expanded {
        KodeIcon::ChevronDown
    } else {
        KodeIcon::ChevronRight
    };
    writer.icon_source(toggle.child(1), chevron.source(), context.styles.text.muted);
    writer.end();
    writer.end();

    if repo.expanded {
        emit_repo_branch_children(writer, context, row.child(20), repo);
    }
}

fn emit_repo_branch_children(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    repo: &GitRepoUiEntry,
) {
    let e2 = &context.routes.commit_e2;
    for (idx, branch) in repo.branches.iter().take(12).enumerate() {
        let child = node.child(idx as u64 + 1);
        let is_current = branch == &repo.branch;
        writer.begin_container(child, context.styles.shell.controls.menu_item);
        apply_row_height(writer, BRANCH_ROW_HEIGHT_PX - 2.0);
        if repo.is_active && !is_current {
            let full_ref = format!("refs/heads/{branch}");
            let ref_id = context.intern(&full_ref);
            writer.on_click(context.routes.checkout_branch.bind(ref_id));
        } else {
            writer.on_click(e2.bind(CommitE2Msg::SwitchGitRepo(repo.index as u64).encode()));
        }
        let pad = child.child(1);
        writer.begin_container(pad, context.styles.shell.frame.fit_row);
        if let Ok(over) = LayoutOverride::new_checked(18.0, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W) {
            writer.set_layout_override(over);
        }
        writer.end();
        let icon = if is_current {
            KodeIcon::Tag
        } else {
            KodeIcon::GitBranch
        };
        let fg = if is_current {
            context.styles.text.warn
        } else {
            context.styles.text.muted
        };
        writer.icon_source(child.child(2), icon.source(), fg);
        writer.text_styled(
            child.child(3),
            if is_current {
                context.styles.text.body
            } else {
                context.styles.text.muted
            },
            branch,
        );
        writer.end();
    }
}

fn emit_common_branches_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    common: &[String],
) {
    emit_separator(writer, context, node.child(0));
    let header = node.child(1);
    writer.begin_container(header, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    writer.icon_source(
        header.child(1),
        KodeIcon::ChevronDown.source(),
        context.styles.text.muted,
    );
    writer.text_static(header.child(2), context.styles.text.dim, "Common Local Branches");
    writer.end();
    for (idx, branch) in common.iter().take(8).enumerate() {
        let row = node.child(10 + idx as u64);
        let full_ref = format!("refs/heads/{branch}");
        let ref_id = context.intern(&full_ref);
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
        writer.on_click(context.routes.checkout_branch.bind(ref_id));
        writer.icon_source(
            row.child(1),
            KodeIcon::GitBranch.source(),
            context.styles.text.muted,
        );
        writer.text_styled(row.child(2), context.styles.text.body, branch);
        spacer(writer, context, row.child(3));
        let tag = tr("git-branch-section-local");
        writer.text_styled(row.child(4), context.styles.text.dim, &tag);
        writer.end();
    }
}

/// Emits a calm, muted non-Git empty state with optional `Initialize Repository` action.
pub(super) fn emit_no_repos_empty_state(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    let label = if multi.scanning {
        "Scanning repositories..."
    } else if multi.initializing {
        "Initializing repository..."
    } else {
        "No Git repositories found"
    };
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_static(node.child(1), context.styles.text.muted, label);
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
