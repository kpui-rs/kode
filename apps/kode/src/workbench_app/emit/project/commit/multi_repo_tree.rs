// @author kongweiguang
#![deny(unsafe_code)]

//! Hierarchical multi-repository Changes tree matching the 1:1 reference Commit panel:
//! Root (`Changes`, indent 0) -> Repo row (`12x12` color square + branch pill, indent 16)
//! -> Compacted dir row (indent 32) -> File row (indent 48, no M/D/U badges).

use std::collections::BTreeSet;

use kode_git::ChangeTreeEntry;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::actions::CommitE2Msg;
use super::repo_palette::{effective_commit_panel_width, emit_indent_spacer};
use super::tree::{CommitTreeRow, build_compacted_dir_rows};
use super::tree_rows::{
    FolderRowSpec, RepoRowSpec, RootBucketSpec, commit_ui_font_px, emit_file_row,
    emit_folder_row, emit_repo_row, emit_root_bucket_row, file_label_budget_px,
    truncate_commit_label,
};
use super::widgets::{BucketSummary, FIXED_ICON_PX, emit_checkbox, emit_fixed_icon};
use crate::icons::file_icons::EntryKind;
use crate::workbench_app::controller::git_multi_repo::{RepoCommitGroupUi, entry_file_status};
use crate::workbench_app::emit::common::{RenderContext, git_style, text_button};
use crate::workbench_app::i18n::tr;

/// Emits a calm muted empty state when a workspace has zero Git repositories.
pub(super) fn emit_no_repos_commit_state(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    let message = if multi.scanning {
        tr("git-commit-scanning-repos")
    } else if multi.initializing {
        tr("git-commit-init-repo-progress")
    } else {
        tr("git-commit-no-repos")
    };
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_styled(node.child(1), context.styles.text.muted, &message);
        if !multi.scanning && !multi.initializing {
            let init_label = tr("git-commit-init-repo-btn");
            writer.container(node.child(2), context.styles.shell.frame.fit_row, |writer| {
                text_button(
                    writer,
                    node.child(3),
                    context.styles.shell.controls.button_for(&init_label, false),
                    &init_label,
                    context.styles.text.body,
                    context.routes.commit_e2.bind(CommitE2Msg::InitWorkspaceRepo.encode()),
                );
            });
        }
    });
}

/// Emits the 4-level hierarchical multi-repo Changes tree (`Root -> Repo -> Dir -> File`).
pub(super) fn emit_multi_repo_commit_groups(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let multi = &context.shell.w6.git_multi;
    let dirty_groups: Vec<&RepoCommitGroupUi> = multi
        .commit_groups
        .iter()
        .filter(|g| !g.entries.is_empty())
        .collect();
    if dirty_groups.is_empty() {
        let label = tr("git-commit-multi-clean");
        writer.text_styled(node.child(1), context.styles.text.dim, &label);
        return;
    }

    let all_entries: Vec<&ChangeTreeEntry> = dirty_groups
        .iter()
        .flat_map(|g| g.entries.iter())
        .collect();
    let root_summary = BucketSummary::from_entries(&all_entries);
    let root_collapsed = context.shell.commit_drawers.changes_root_collapsed;
    let no_file_selected = context.shell.commit_drawers.tree_nav.selected_path().is_none();
    let e2 = &context.routes.commit_e2;

    emit_root_bucket_row(
        writer,
        context,
        node.child(10),
        RootBucketSpec {
            label: &tr("git-commit-bucket-changes"),
            summary: root_summary,
            collapsed: root_collapsed,
            selected: no_file_selected,
            toggle_collapse: e2.bind(CommitE2Msg::ToggleChangesRoot.encode()),
            toggle_stage: e2.bind(CommitE2Msg::ToggleStageChangesRoot.encode()),
        },
    );
    if root_collapsed {
        return;
    }
    for group in dirty_groups {
        emit_dirty_repo_subtree(writer, context, node, group);
    }
}

fn emit_dirty_repo_subtree(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    group: &RepoCommitGroupUi,
) {
    let multi = &context.shell.w6.git_multi;
    let e2 = &context.routes.commit_e2;
    let repo_collapsed = multi.collapsed_commit_repos.contains(&group.repo_index);
    let group_node = node.child(100 + (group.repo_index as u64) * 1_000);
    let repo_refs: Vec<&ChangeTreeEntry> = group.entries.iter().collect();
    let repo_summary = BucketSummary::from_entries(&repo_refs);
    let is_active = multi.active_index == Some(group.repo_index);
    let stage_action = if is_active {
        e2.bind(CommitE2Msg::ToggleStageChangesRoot.encode())
    } else {
        e2.bind(CommitE2Msg::SwitchAndToggleStageRepo(group.repo_index as u64).encode())
    };
    emit_repo_row(
        writer, context, group_node,
        RepoRowSpec {
            repo_name: &group.repo_name, branch: &group.branch, summary: repo_summary,
            collapsed: repo_collapsed, indent_px: 16.0,
            toggle_collapse: e2.bind(CommitE2Msg::ToggleCommitRepoCollapse(group.repo_index as u64).encode()),
            toggle_stage: stage_action,
        },
    );
    if repo_collapsed {
        return;
    }
    let empty_collapsed = BTreeSet::new();
    let collapsed_set = if is_active { &context.shell.commit_collapsed_folders } else { &empty_collapsed };
    let mut rows = Vec::with_capacity(repo_refs.len() + 4);
    build_compacted_dir_rows(&repo_refs, collapsed_set, 0, 0, 2, &mut rows);
    for (idx, row_item) in rows.into_iter().take(128).enumerate() {
        let child_node = group_node.child(100 + idx as u64);
        match row_item {
            CommitTreeRow::Folder { path, display_label, depth, collapsed, .. } => {
                let summary = if is_active {
                    let raw = context.view.commit_folders.get(&path).copied().unwrap_or_default();
                    BucketSummary { total: raw.total(), state: raw.state() }
                } else {
                    folder_bucket_summary(&group.entries, &path)
                };
                emit_folder_row(
                    writer, context, child_node,
                    FolderRowSpec { folder: &path, display_label: &display_label, summary, collapsed, indent_px: f32::from(depth) * 16.0 },
                );
            }
            CommitTreeRow::File { entry, display_name, depth, .. } => {
                let indent_px = f32::from(depth) * 16.0;
                if is_active {
                    emit_file_row(writer, context, child_node, entry, display_name, indent_px);
                } else {
                    emit_inactive_repo_file_row(writer, context, child_node, entry, display_name, indent_px, group.repo_index);
                }
            }
            CommitTreeRow::RootBucket { .. } | CommitTreeRow::StatusHeader { .. } => {}
        }
    }
}

/// Computes folder summary directly from cached entries for non-active repositories.
fn folder_bucket_summary(entries: &[ChangeTreeEntry], folder: &str) -> BucketSummary {
    let prefix = format!("{folder}/");
    let matching: Vec<&ChangeTreeEntry> = entries
        .iter()
        .filter(|e| e.path().starts_with(&prefix))
        .collect();
    BucketSummary::from_entries(&matching)
}

fn emit_inactive_repo_file_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &ChangeTreeEntry,
    display_name: &str,
    indent_px: f32,
    repo_index: usize,
) {
    let e2 = &context.routes.commit_e2;
    let path_id = context.intern(entry.path());
    let packed = super::multi_repo_actions::pack_repo_path(repo_index, path_id);
    let diff_action = e2.bind(CommitE2Msg::SwitchAndOpenDiff(packed).encode());
    let stage_action = e2.bind(CommitE2Msg::SwitchAndToggleStageFile(packed).encode());
    let menu_action = e2.bind(CommitE2Msg::SwitchAndOpenRowContextMenu(packed).encode());
    let status_fg = git_style(context, entry_file_status(entry));
    let stage_lbl = tr("git-tree-stage-toggle");
    let (file_icon_src, file_icon_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        display_name,
        EntryKind::File,
    );
    writer.begin_container(row, context.styles.shell.dock.tree_row);
    writer.on_click(diff_action);
    writer.on_secondary_click(menu_action);
    writer.a11y(SemanticRole::TreeItem, entry.path());
    emit_indent_spacer(writer, context, row.child(4), indent_px);
    emit_checkbox(writer, context, row.child(1), entry.stage_state(), Some(stage_action), &stage_lbl);
    emit_fixed_icon(writer, context, row.child(2), file_icon_src, file_icon_style, FIXED_ICON_PX);
    let font_px = commit_ui_font_px(context);
    let budget_px = file_label_budget_px(effective_commit_panel_width(context), indent_px, false);
    let display_label = truncate_commit_label(display_name, budget_px, font_px);
    writer.text_styled(row.child(3), status_fg, &display_label);
    writer.end();
}
