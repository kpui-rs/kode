// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-repository color-badged list and calm non-Git empty state for the Branch Popup.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
use crate::workbench_app::emit::common::{RenderContext, spacer, text_button};
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
use crate::workbench_app::i18n::tr;

use super::actions_view::emit_separator;
use super::apply_row_height;
use super::super::branch_actions::{BRANCH_LIST_WIDTH_PX, BRANCH_POPUP_ROW_HEIGHT_PX};
use super::widgets::{
    apply_fixed_size, emit_amber_tag_icon, emit_fixed_spacer, emit_repo_color_square,
    format_ahead_behind,
};

/// Resolves `(ahead, behind)` counts for `branch_name` inside the active repository.
fn active_repo_ahead_behind(
    context: &RenderContext<'_>,
    repo: &GitRepoUiEntry,
    branch_name: &str,
) -> Option<String> {
    if !repo.is_active {
        return None;
    }
    if let Some(entry) = context
        .view
        .branches
        .local()
        .iter()
        .find(|b| b.name() == branch_name)
    {
        return format_ahead_behind(entry.ahead(), entry.behind());
    }
    context
        .view
        .git_log
        .refs
        .iter()
        .find(|r| r.kind == kode_git::GitRefKind::Local && r.name == branch_name)
        .and_then(|r| format_ahead_behind(u64::from(r.ahead), u64::from(r.behind)))
}

/// Maximum repository rows emitted concurrently inside the multi-repo popup section.
const MAX_VISIBLE_REPO_ROWS: usize = 10;

/// Emits the color-badged multi-repo list (`kpui`, `kode`, `kpui-docs`, ...) matching `ref-4`.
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
    let matching: Vec<&GitRepoUiEntry> = multi
        .repos
        .iter()
        .filter(|repo| {
            query.is_empty()
                || repo.name.to_lowercase().contains(&query)
                || repo.branch.to_lowercase().contains(&query)
                || repo
                    .branches
                    .iter()
                    .any(|b| b.to_lowercase().contains(&query))
        })
        .collect();
    if matching.is_empty() {
        return;
    }
    emit_separator(writer, context, node.child(0));
    for (emitted, repo) in matching.into_iter().take(MAX_VISIBLE_REPO_ROWS).enumerate() {
        emit_repo_row(writer, context, node.child(10 + emitted as u64 * 100), repo);
    }
}

/// Emits one `26px` repo row: `[12×12 color square] name` left, `branch >` right.
fn emit_repo_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    repo: &GitRepoUiEntry,
) {
    let e2 = &context.routes.commit_e2;
    let kb_selected = super::super::branch_actions::nav::is_selected(
        context.shell,
        &context.view.branches,
        &context.view.branch,
        &super::super::branch_actions::nav::NavTarget::MultiRepo(repo.index),
    );
    let row_style = if repo.is_active || kb_selected {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.controls.menu_item
    };
    writer.begin_container(row, row_style);
    apply_row_height(writer, BRANCH_POPUP_ROW_HEIGHT_PX);
    writer.a11y(SemanticRole::ListItem, &repo.name);

    // Keep row selection and branch expansion as sibling click targets (never nested).
    let main_target = row.child(6);
    writer.begin_container(main_target, context.styles.shell.frame.topbar_group);
    apply_fixed_size(
        writer,
        BRANCH_LIST_WIDTH_PX - 48.0,
        BRANCH_POPUP_ROW_HEIGHT_PX,
    );
    writer.on_click(e2.bind(CommitE2Msg::SwitchGitRepo(repo.index as u64).encode()));
    emit_repo_color_square(writer, context, main_target.child(1), &repo.name);
    emit_fixed_spacer(writer, context, main_target.child(7), 4.0);
    let name_style = if repo.is_active {
        context.styles.text.title
    } else {
        context.styles.text.body
    };
    writer.text_styled(main_target.child(2), name_style, &repo.name);
    spacer(writer, context, main_target.child(3));
    let branch_text = if repo.branch.is_empty() {
        tr("git-branch-detached")
    } else {
        repo.branch.clone()
    };
    writer.text_styled(main_target.child(4), context.styles.text.dim, &branch_text);
    if let Some(sync) = active_repo_ahead_behind(context, repo, &repo.branch) {
        emit_fixed_spacer(writer, context, main_target.child(8), 4.0);
        writer.text_styled(main_target.child(9), context.styles.text.muted, &sync);
    }
    writer.end();

    let toggle = row.child(5);
    writer.begin_container(toggle, context.styles.shell.controls.icon_button);
    apply_fixed_size(writer, 20.0, 20.0);
    writer.on_click(e2.bind(CommitE2Msg::ToggleBranchRepoExpand(repo.index as u64).encode()));
    let chevron = if repo.expanded {
        KodeIcon::ChevronDown
    } else {
        KodeIcon::ChevronRight
    };
    writer.icon_source(toggle.child(1), chevron.source(), context.styles.text.muted);
    apply_fixed_size(writer, 12.0, 12.0);
    writer.end();
    writer.end();

    if repo.expanded {
        emit_repo_branch_children(writer, context, row.child(20), repo);
    }
}

/// Emits indented local branches inside one expanded multi-repo row.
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
        let kb_selected = super::super::branch_actions::nav::is_selected(
            context.shell,
            &context.view.branches,
            &context.view.branch,
            &super::super::branch_actions::nav::NavTarget::MultiRepoBranch {
                repo_index: repo.index,
                branch: branch.clone(),
            },
        );
        let row_style = if kb_selected {
            context.styles.shell.dock.tree_row_selected
        } else {
            context.styles.shell.controls.menu_item
        };
        writer.begin_container(child, row_style);
        apply_row_height(writer, BRANCH_POPUP_ROW_HEIGHT_PX);
        if repo.is_active && !is_current {
            let full_ref = format!("refs/heads/{branch}");
            let ref_id = context.intern(&full_ref);
            writer.on_click(context.routes.checkout_branch.bind(ref_id));
        } else {
            writer.on_click(e2.bind(CommitE2Msg::SwitchGitRepo(repo.index as u64).encode()));
        }
        emit_fixed_spacer(writer, context, child.child(1), 20.0);
        if is_current {
            emit_amber_tag_icon(writer, context, child.child(2));
        } else {
            writer.icon_source(
                child.child(2),
                KodeIcon::GitBranch.source(),
                context.styles.text.muted,
            );
            apply_fixed_size(writer, 14.0, 14.0);
        }
        writer.text_styled(
            child.child(3),
            if is_current {
                context.styles.text.body
            } else {
                context.styles.text.muted
            },
            branch,
        );
        if let Some(sync) = active_repo_ahead_behind(context, repo, branch) {
            spacer(writer, context, child.child(4));
            writer.text_styled(child.child(5), context.styles.text.muted, &sync);
        }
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
        tr("git-commit-scanning-repos")
    } else if multi.initializing {
        tr("git-commit-init-repo-progress")
    } else {
        tr("git-commit-no-repos")
    };
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_styled(node.child(1), context.styles.text.muted, &label);
        if !multi.scanning && !multi.initializing {
            let init_label = tr("git-commit-init-repo-btn");
            writer.container(node.child(2), context.styles.shell.frame.fit_row, |writer| {
                text_button(
                    writer,
                    node.child(3),
                    context.styles.shell.controls.button_for(&init_label, false),
                    &init_label,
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
