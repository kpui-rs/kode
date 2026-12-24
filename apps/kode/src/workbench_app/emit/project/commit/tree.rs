// @author kongweiguang

//! Tri-state checkbox change tree for `Status`, `Directory`, and `Flat` groupings.

use std::collections::BTreeSet;

use kode_git::{ChangeTreeEntry, FolderStateSummary, StageCheckState};
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, git_style};
use crate::workbench_app::shell_state::CommitGroup;
use kode_core::workspace::GitFileStatus;

/// Emits the live tri-state change tree in the selected grouping without touching the Git index.
pub(super) fn emit_tree(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let entries = &context.view.commit_entries;
    if entries.is_empty() {
        writer.text_static(node.child(1), context.styles.text.dim, "无变更");
        return;
    }
    match context.shell.commit_group {
        CommitGroup::Flat => emit_flat(writer, context, node, entries),
        CommitGroup::Status => emit_by_status(writer, context, node, entries),
        CommitGroup::Directory => emit_by_dir(writer, context, node, entries),
    }
}

/// Emits all changed files as a flat sorted list with individual tri-state checkboxes.
fn emit_flat(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entries: &[ChangeTreeEntry],
) {
    for (index, entry) in entries.iter().enumerate() {
        emit_file_row(
            writer,
            context,
            node.child(100 + index as u64),
            entry,
            entry.path(),
        );
    }
}

/// Emits changed files grouped by staged/unstaged/conflict bucket without mutating index state.
fn emit_by_status(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entries: &[ChangeTreeEntry],
) {
    let groups = [
        ("已暂存", StageCheckState::FullyStaged),
        ("部分暂存", StageCheckState::PartiallyStaged),
        ("冲突", StageCheckState::Conflict),
        ("未暂存", StageCheckState::Unstaged),
    ];
    let mut row_id = 100_u64;
    for (group_index, (title, target_state)) in groups.into_iter().enumerate() {
        let bucket: Vec<&ChangeTreeEntry> = entries
            .iter()
            .filter(|e| e.stage_state() == target_state)
            .collect();
        if bucket.is_empty() {
            continue;
        }
        let header = node.child(10 + group_index as u64);
        let label = format!("{title} ({})", bucket.len());
        writer.container(header, context.styles.shell.dock.tree_row, |writer| {
            writer.text_styled(header.child(1), context.styles.text.dim, &label);
        });
        for entry in bucket {
            emit_file_row(writer, context, node.child(row_id), entry, entry.path());
            row_id = row_id.saturating_add(1);
        }
    }
}

/// Emits folder headers with accurate aggregated tri-state across collapsed subtrees.
fn emit_by_dir(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entries: &[ChangeTreeEntry],
) {
    let mut emitted_folders = BTreeSet::new();
    let mut folder_id = 10_u64;
    let mut row_id = 100_u64;
    for entry in entries {
        let folder = entry
            .path()
            .rsplit_once('/')
            .map_or("", |(parent, _)| parent);
        if is_hidden_by_ancestor(folder, &context.shell.commit_collapsed_folders) {
            continue;
        }
        if !folder.is_empty() && emitted_folders.insert(folder.to_owned()) {
            let summary = context
                .view
                .commit_folders
                .get(folder)
                .copied()
                .unwrap_or_default();
            emit_folder_row(
                writer,
                context,
                node.child(folder_id),
                folder,
                summary,
                context.shell.commit_collapsed_folders.contains(folder),
            );
            folder_id = folder_id.saturating_add(1);
        }
        if !folder.is_empty() && context.shell.commit_collapsed_folders.contains(folder) {
            continue;
        }
        let label = if folder.is_empty() {
            entry.path()
        } else {
            entry
                .path()
                .rsplit_once('/')
                .map_or(entry.path(), |(_, file)| file)
        };
        emit_file_row(writer, context, node.child(row_id), entry, label);
        row_id = row_id.saturating_add(1);
    }
}

/// Checks whether any strict ancestor of `folder` is currently collapsed.
fn is_hidden_by_ancestor(folder: &str, collapsed: &BTreeSet<String>) -> bool {
    let mut cursor = folder;
    while let Some((parent, _)) = cursor.rsplit_once('/') {
        if collapsed.contains(parent) {
            return true;
        }
        cursor = parent;
    }
    false
}

/// Emits one folder row with expand chevron, aggregated tri-state checkbox, and child count.
fn emit_folder_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    folder: &str,
    summary: FolderStateSummary,
    collapsed: bool,
) {
    let folder_id = context.intern(folder);
    let chevron = if collapsed {
        IconId::ChevronRight
    } else {
        IconId::ChevronDown
    };
    let state = summary.state();
    let check_style = checkbox_style(context, state);
    let title = format!("{folder} ({})", summary.total());
    writer.container(row, context.styles.shell.dock.tree_row, |writer| {
        writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
        writer.on_click(context.routes.toggle_commit_folder.bind(folder_id));
        writer.icon(row.child(2), chevron, context.styles.text.muted);
        writer.end();

        writer.begin_container(row.child(3), context.styles.shell.frame.topbar_group);
        if state != StageCheckState::Conflict {
            writer.on_click(context.routes.toggle_stage_folder.bind(folder_id));
        }
        writer.text_static(row.child(4), check_style, state.glyph());
        writer.end();

        writer.icon(row.child(5), IconId::Folder, context.styles.text.muted);
        writer.text_styled(row.child(6), context.styles.text.dim, &title);
    });
}

/// Emits one file row with tri-state checkbox, open-file click target, and Git status badge.
fn emit_file_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &ChangeTreeEntry,
    display_name: &str,
) {
    let path_id = context.intern(entry.path());
    let state = entry.stage_state();
    let check_style = checkbox_style(context, state);
    let status = entry_file_status(entry);
    writer.container(row, context.styles.shell.dock.tree_row, |writer| {
        writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
        writer.on_click(context.routes.toggle_stage_file.bind(path_id));
        writer.text_static(row.child(2), check_style, state.glyph());
        writer.end();

        writer.begin_container(row.child(3), context.styles.shell.frame.topbar_group);
        writer.on_click(context.routes.open_file.bind(path_id));
        writer.icon(row.child(4), IconId::File, context.styles.text.muted);
        writer.text_styled(row.child(5), context.styles.text.body, display_name);
        writer.end();

        writer.text_static(row.child(6), git_style(context, status), entry.badge());
    });
}

/// Maps a tri-state checkbox value to its semantic text color.
const fn checkbox_style(
    context: &RenderContext<'_>,
    state: StageCheckState,
) -> kpui::prelude::StyleId {
    match state {
        StageCheckState::FullyStaged => context.styles.text.accent,
        StageCheckState::PartiallyStaged => context.styles.text.warn,
        StageCheckState::Conflict => context.styles.text.error,
        _ => context.styles.text.muted,
    }
}

/// Converts a `ChangeTreeEntry` badge into the shared workspace status color token.
const fn entry_file_status(entry: &ChangeTreeEntry) -> GitFileStatus {
    if matches!(entry.stage_state(), StageCheckState::Conflict) {
        GitFileStatus::Conflict
    } else if entry.is_untracked() {
        GitFileStatus::Untracked
    } else if entry.is_deleted() {
        GitFileStatus::Deleted
    } else if entry.is_added() {
        GitFileStatus::Added
    } else {
        GitFileStatus::Modified
    }
}
