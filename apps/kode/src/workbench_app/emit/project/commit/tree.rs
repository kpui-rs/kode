// @author kongweiguang

//! Tri-state checkbox change tree for `Status`, `Directory`, and `Flat` groupings.

use std::collections::{BTreeMap, BTreeSet};

use kode_git::{ChangeTreeEntry, FolderStateSummary, StageCheckState};
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, git_style};
use crate::workbench_app::shell_state::CommitGroup;
use kode_core::workspace::GitFileStatus;

/// Disjoint `LocalNodeKey` namespaces preventing collisions across headers, folders, and files.
const STATUS_HEADER_KEY_BASE: u64 = 0x0100_0000;
const FOLDER_KEY_BASE: u64 = 0x1000_0000;
const FILE_KEY_BASE: u64 = 0x2000_0000;

/// One flattened row produced by the top-down directory tree builder.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DirTreeRow<'a> {
    Folder {
        path: String,
        key: u64,
        collapsed: bool,
    },
    File {
        entry: &'a ChangeTreeEntry,
        display_name: &'a str,
        key: u64,
    },
}

/// Internal ancestor tree node keyed by directory segment path.
#[derive(Default)]
struct DirNode<'a> {
    folders: BTreeMap<String, Self>,
    files: Vec<(&'a str, &'a ChangeTreeEntry)>,
}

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
            node.child(FILE_KEY_BASE.saturating_add(index as u64)),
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
    let mut file_index = 0_u64;
    for (group_index, (title, target_state)) in groups.into_iter().enumerate() {
        let bucket: Vec<&ChangeTreeEntry> = entries
            .iter()
            .filter(|e| e.stage_state() == target_state)
            .collect();
        if bucket.is_empty() {
            continue;
        }
        let header = node.child(STATUS_HEADER_KEY_BASE.saturating_add(group_index as u64));
        let label = format!("{title} ({})", bucket.len());
        writer.container(header, context.styles.shell.dock.tree_row, |writer| {
            writer.text_styled(header.child(1), context.styles.text.dim, &label);
        });
        for entry in bucket {
            emit_file_row(
                writer,
                context,
                node.child(FILE_KEY_BASE.saturating_add(file_index)),
                entry,
                entry.path(),
            );
            file_index = file_index.saturating_add(1);
        }
    }
}

/// Emits an explicit top-down ancestor directory tree with disjoint folder and file keys.
fn emit_by_dir(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entries: &[ChangeTreeEntry],
) {
    let rows = build_dir_tree_rows(entries, &context.shell.commit_collapsed_folders);
    for row in rows {
        match row {
            DirTreeRow::Folder {
                path,
                key,
                collapsed,
            } => {
                let summary = context
                    .view
                    .commit_folders
                    .get(&path)
                    .copied()
                    .unwrap_or_default();
                emit_folder_row(writer, context, node.child(key), &path, summary, collapsed);
            }
            DirTreeRow::File {
                entry,
                display_name,
                key,
            } => emit_file_row(writer, context, node.child(key), entry, display_name),
        }
    }
}

/// Builds visible directory rows top-down so collapsing an ancestor keeps the ancestor row visible.
fn build_dir_tree_rows<'a>(
    entries: &'a [ChangeTreeEntry],
    collapsed: &BTreeSet<String>,
) -> Vec<DirTreeRow<'a>> {
    let mut root = DirNode::default();
    for entry in entries {
        let mut cursor = &mut root;
        let path = entry.path();
        let mut segments = path.split('/').peekable();
        let mut file_name = path;
        while let Some(segment) = segments.next() {
            if segments.peek().is_none() {
                file_name = segment;
                break;
            }
            cursor = cursor.folders.entry(segment.to_owned()).or_default();
        }
        cursor.files.push((file_name, entry));
    }

    let mut rows = Vec::new();
    let mut next_folder_idx = 0_u64;
    let mut next_file_idx = 0_u64;
    flatten_dir_node(
        &root,
        "",
        collapsed,
        &mut next_folder_idx,
        &mut next_file_idx,
        &mut rows,
    );
    rows
}

/// Recursively emits folders and files while pruning only descendants of collapsed folders.
fn flatten_dir_node<'a>(
    node: &DirNode<'a>,
    prefix: &str,
    collapsed: &BTreeSet<String>,
    next_folder_idx: &mut u64,
    next_file_idx: &mut u64,
    rows: &mut Vec<DirTreeRow<'a>>,
) {
    for (segment, child) in &node.folders {
        let path = if prefix.is_empty() {
            segment.clone()
        } else {
            format!("{prefix}/{segment}")
        };
        let is_collapsed = collapsed.contains(&path);
        let key = FOLDER_KEY_BASE.saturating_add(*next_folder_idx);
        *next_folder_idx = next_folder_idx.saturating_add(1);
        rows.push(DirTreeRow::Folder {
            path: path.clone(),
            key,
            collapsed: is_collapsed,
        });
        if !is_collapsed {
            flatten_dir_node(
                child,
                &path,
                collapsed,
                next_folder_idx,
                next_file_idx,
                rows,
            );
        }
    }
    for (display_name, entry) in &node.files {
        let key = FILE_KEY_BASE.saturating_add(*next_file_idx);
        *next_file_idx = next_file_idx.saturating_add(1);
        rows.push(DirTreeRow::File {
            entry,
            display_name,
            key,
        });
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use kode_git::{GitStatusEntry, build_change_entries};

    fn untracked_entries(paths: &[&str]) -> Vec<ChangeTreeEntry> {
        let status_entries: Vec<GitStatusEntry> = paths
            .iter()
            .map(|path| GitStatusEntry::Untracked(path.as_bytes().to_vec()))
            .collect();
        build_change_entries(&status_entries)
    }

    #[test]
    fn collapse_all_keeps_top_level_ancestor_visible_and_expandable() {
        let entries = untracked_entries(&["src/ui/a.rs"]);
        let collapsed: BTreeSet<String> =
            ["src", "src/ui"].into_iter().map(str::to_owned).collect();

        let rows = build_dir_tree_rows(&entries, &collapsed);
        assert_eq!(rows.len(), 1);
        assert!(matches!(
            &rows[0],
            DirTreeRow::Folder {
                path,
                collapsed: true,
                key,
            } if path == "src" && *key == FOLDER_KEY_BASE
        ));

        let only_child_collapsed: BTreeSet<String> =
            ["src/ui"].into_iter().map(str::to_owned).collect();
        let expanded_root = build_dir_tree_rows(&entries, &only_child_collapsed);
        assert_eq!(expanded_root.len(), 2);
        assert!(matches!(
            &expanded_root[0],
            DirTreeRow::Folder { path, collapsed: false, .. } if path == "src"
        ));
        assert!(matches!(
            &expanded_root[1],
            DirTreeRow::Folder { path, collapsed: true, .. } if path == "src/ui"
        ));
    }

    #[test]
    fn large_directory_tree_assigns_disjoint_unique_keys() {
        let paths: Vec<String> = (0..120)
            .map(|idx| format!("dir_{idx:03}/file.rs"))
            .collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let entries = untracked_entries(&refs);
        let rows = build_dir_tree_rows(&entries, &BTreeSet::new());
        assert_eq!(rows.len(), 240);

        let mut seen = BTreeSet::new();
        for row in rows {
            let key = match row {
                DirTreeRow::Folder { key, .. } => {
                    assert!((FOLDER_KEY_BASE..FILE_KEY_BASE).contains(&key));
                    key
                }
                DirTreeRow::File { key, .. } => {
                    assert!(key >= FILE_KEY_BASE);
                    key
                }
            };
            assert!(seen.insert(key), "duplicate node key detected: {key:#x}");
        }
    }
}
