// @author kongweiguang
#![deny(unsafe_code)]

//! Dual-root (`Changes` / `Unversioned Files`) tri-state change tree for `Status`, `Directory`, and `Flat`.

use std::collections::{BTreeMap, BTreeSet};

#[path = "tree_nav.rs"]
pub(crate) mod nav;

use kode_git::{ChangeTreeEntry, StageCheckState};
use kpui::prelude::{NodeKey, SlotWriter};

use super::actions::CommitE2Msg;
use super::tree_rows::{RootBucketSpec, emit_file_row, emit_folder_row, emit_root_bucket_row};
use super::widgets::BucketSummary;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::{CommitGroup, ListViewport};

/// Disjoint `LocalNodeKey` namespaces preventing collisions across roots, headers, folders, and files.
const ROOT_KEY_BASE: u64 = 0x0010_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const STATUS_HEADER_KEY_BASE: u64 = 0x0100_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const FOLDER_KEY_BASE: u64 = 0x1000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const FILE_KEY_BASE: u64 = 0x2000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const UNVERSIONED_FOLDER_OFFSET: u64 = 0x0800_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const UNVERSIONED_FILE_OFFSET: u64 = 0x1000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag

pub(crate) use crate::workbench_app::chrome::tokens::{
    COMMIT_HEADER_OVERHEAD_PX, COMMIT_ROW_HEIGHT_PX,
};

/// Counts the exact flattened commit-tree rows for the active grouping mode and collapse set.
pub(crate) fn commit_tree_row_count(
    entries: &[ChangeTreeEntry],
    group: CommitGroup,
    collapsed: &BTreeSet<String>,
) -> usize {
    if entries.is_empty() {
        return 0;
    }
    build_tree_rows(entries, group, collapsed, RootCollapse::default()).len()
}

/// Collapse flags for the two top-level IDEA Commit buckets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RootCollapse {
    changes: bool,
    unversioned: bool,
}

/// Identifies the two independent IDEA Commit top-level root groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RootBucketKind {
    Changes,
    Unversioned,
}

/// One flattened row emitted through the shared bounded `ListViewport`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CommitTreeRow<'a> {
    RootBucket { kind: RootBucketKind, summary: BucketSummary, collapsed: bool, key: u64 },
    StatusHeader { title: &'static str, count: usize, key: u64 },
    Folder { path: String, key: u64, collapsed: bool },
    File { entry: &'a ChangeTreeEntry, display_name: &'a str, show_parent_hint: bool, key: u64 },
}

/// Internal ancestor tree node keyed by directory segment path.
#[derive(Default)]
struct DirNode<'a> {
    folders: BTreeMap<String, Self>,
    files: Vec<(&'a str, &'a ChangeTreeEntry)>,
}

/// Partitions entries into tracked `Changes` and untracked `Unversioned Files` slices.
fn partition_buckets(entries: &[ChangeTreeEntry]) -> (Vec<&ChangeTreeEntry>, Vec<&ChangeTreeEntry>) {
    let mut changes = Vec::new();
    let mut unversioned = Vec::new();
    for entry in entries {
        if entry.is_untracked() {
            unversioned.push(entry);
        } else {
            changes.push(entry);
        }
    }
    (changes, unversioned)
}

/// Builds the full visible row list split cleanly into `Changes (N)` and `Unversioned Files (N)`.
fn build_tree_rows<'a>(
    entries: &'a [ChangeTreeEntry],
    group: CommitGroup,
    collapsed: &BTreeSet<String>,
    roots: RootCollapse,
) -> Vec<CommitTreeRow<'a>> {
    let (changes, unversioned) = partition_buckets(entries);
    let mut rows = Vec::with_capacity(entries.len() + 6);
    if !changes.is_empty() {
        let summary = BucketSummary::from_entries(&changes);
        rows.push(CommitTreeRow::RootBucket {
            kind: RootBucketKind::Changes,
            summary,
            collapsed: roots.changes,
            key: ROOT_KEY_BASE,
        });
        if !roots.changes {
            append_bucket_rows(&changes, group, collapsed, 0, 0, &mut rows);
        }
    }
    if !unversioned.is_empty() {
        let summary = BucketSummary::from_entries(&unversioned);
        rows.push(CommitTreeRow::RootBucket {
            kind: RootBucketKind::Unversioned,
            summary,
            collapsed: roots.unversioned,
            key: ROOT_KEY_BASE + 1,
        });
        if !roots.unversioned {
            match group {
                CommitGroup::Directory => append_dir_rows(
                    &unversioned,
                    collapsed,
                    UNVERSIONED_FOLDER_OFFSET,
                    UNVERSIONED_FILE_OFFSET,
                    &mut rows,
                ),
                CommitGroup::Flat | CommitGroup::Status => {
                    append_flat_rows(&unversioned, UNVERSIONED_FILE_OFFSET, &mut rows);
                }
            }
        }
    }
    rows
}

fn append_bucket_rows<'a>(
    bucket: &[&'a ChangeTreeEntry],
    group: CommitGroup,
    collapsed: &BTreeSet<String>,
    folder_offset: u64,
    file_offset: u64,
    rows: &mut Vec<CommitTreeRow<'a>>,
) {
    match group {
        CommitGroup::Flat => append_flat_rows(bucket, file_offset, rows),
        CommitGroup::Status => append_status_rows(bucket, file_offset, rows),
        CommitGroup::Directory => append_dir_rows(bucket, collapsed, folder_offset, file_offset, rows),
    }
}

/// Emits the live dual-root tri-state change tree in bounded `O(viewport)` time.
pub(super) fn emit_tree(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    if emit_special_tree_states(writer, context, node) {
        return;
    }
    emit_single_repo_tree(writer, context, node);
}

fn emit_special_tree_states(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) -> bool {
    let multi = &context.shell.w6.git_multi;
    let has_any_repo = !multi.repos.is_empty()
        || !context.view.commit_entries.is_empty()
        || (!context.view.branch.trim().is_empty() && context.view.branch != "No repository");
    if !has_any_repo {
        super::multi_repo_tree::emit_no_repos_commit_state(writer, context, node.child(1));
        return true;
    }
    if multi.is_multi_repo() {
        super::multi_repo_tree::emit_multi_repo_commit_groups(writer, context, node.child(2));
        return true;
    }
    false
}

fn emit_single_repo_tree(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let entries = &context.view.commit_entries;
    if entries.is_empty() {
        let empty = tr("git-commit-no-changes");
        writer.text_styled(node.child(1), context.styles.text.dim, &empty);
        return;
    }
    let drawers = &context.shell.commit_drawers;
    let rows = build_tree_rows(
        entries,
        context.shell.commit_group,
        &context.shell.commit_collapsed_folders,
        RootCollapse {
            changes: drawers.changes_root_collapsed,
            unversioned: drawers.unversioned_root_collapsed,
        },
    );
    let visible_rows = context.view.pane_heights.side_panel_visible_rows(
        context.view.pane_heights.commit_px,
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        COMMIT_HEADER_OVERHEAD_PX,
        COMMIT_ROW_HEIGHT_PX,
    );
    let vp = ListViewport::new(context.shell.w6.scroll.commit, visible_rows, 2, rows.len());
    let range = vp.visible_range();
    let has_scroll = vp
        .scrollbar_thumb(visible_rows as f32 * COMMIT_ROW_HEIGHT_PX)
        .is_some();

    let e2 = &context.routes.commit_e2;
    for row in &rows[range] {
        match row {
            CommitTreeRow::RootBucket { kind, summary, collapsed, key } => {
                let (label, toggle_collapse, toggle_stage) = match kind {
                    RootBucketKind::Changes => (
                        "Changes", // I18N-ALLOW: canonical IDEA root bucket label
                        e2.bind(CommitE2Msg::ToggleChangesRoot.encode()),
                        e2.bind(CommitE2Msg::ToggleStageChangesRoot.encode()),
                    ),
                    RootBucketKind::Unversioned => (
                        "Unversioned Files", // I18N-ALLOW: canonical IDEA root bucket label
                        e2.bind(CommitE2Msg::ToggleUnversionedRoot.encode()),
                        e2.bind(CommitE2Msg::ToggleStageUnversionedRoot.encode()),
                    ),
                };
                emit_root_bucket_row(
                    writer,
                    context,
                    node.child(*key),
                    RootBucketSpec {
                        label,
                        summary: *summary,
                        collapsed: *collapsed,
                        toggle_collapse,
                        toggle_stage,
                    },
                );
            }
            CommitTreeRow::StatusHeader { title, count, key } => {
                let header = node.child(*key);
                let label = format!("{} ({count})", tr(title));
                writer.container(header, context.styles.shell.dock.tree_row, |writer| {
                    writer.text_styled(header.child(1), context.styles.text.dim, &label);
                });
            }
            CommitTreeRow::Folder { path, key, collapsed } => {
                let summary = context.view.commit_folders.get(path).copied().unwrap_or_default();
                emit_folder_row(writer, context, node.child(*key), path, summary, *collapsed);
            }
            CommitTreeRow::File { entry, display_name, show_parent_hint, key } => emit_file_row(
                writer, context, node.child(*key), entry, display_name, *show_parent_hint,
            ),
        }
    }
    if has_scroll {
        writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
        writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
        writer.end();
        writer.end();
    }
}

fn append_flat_rows<'a>(
    entries: &[&'a ChangeTreeEntry],
    file_offset: u64,
    rows: &mut Vec<CommitTreeRow<'a>>,
) {
    for (index, entry) in entries.iter().enumerate() {
        rows.push(CommitTreeRow::File {
            entry,
            display_name: entry.path(),
            show_parent_hint: true,
            key: FILE_KEY_BASE
                .saturating_add(file_offset)
                .saturating_add(index as u64),
        });
    }
}

fn append_status_rows<'a>(
    entries: &[&'a ChangeTreeEntry],
    file_offset: u64,
    rows: &mut Vec<CommitTreeRow<'a>>,
) {
    let groups = [
        ("git-commit-group-staged", StageCheckState::FullyStaged),
        ("git-commit-group-partial", StageCheckState::PartiallyStaged),
        ("git-commit-group-conflict", StageCheckState::Conflict),
        ("git-commit-group-unstaged", StageCheckState::Unstaged),
    ];
    let mut file_index = 0_u64;
    for (group_index, (title, target_state)) in groups.into_iter().enumerate() {
        let bucket: Vec<&ChangeTreeEntry> = entries
            .iter()
            .copied()
            .filter(|e| e.stage_state() == target_state)
            .collect();
        if bucket.is_empty() {
            continue;
        }
        rows.push(CommitTreeRow::StatusHeader {
            title,
            count: bucket.len(),
            key: STATUS_HEADER_KEY_BASE.saturating_add(group_index as u64),
        });
        for entry in bucket {
            rows.push(CommitTreeRow::File {
                entry,
                display_name: entry.path(),
                show_parent_hint: true,
                key: FILE_KEY_BASE
                    .saturating_add(file_offset)
                    .saturating_add(file_index),
            });
            file_index = file_index.saturating_add(1);
        }
    }
}

fn append_dir_rows<'a>(
    entries: &[&'a ChangeTreeEntry],
    collapsed: &BTreeSet<String>,
    folder_offset: u64,
    file_offset: u64,
    rows: &mut Vec<CommitTreeRow<'a>>,
) {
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

    let mut next_folder_idx = 0_u64;
    let mut next_file_idx = 0_u64;
    flatten_dir_node(
        &root,
        "",
        collapsed,
        folder_offset,
        file_offset,
        &mut next_folder_idx,
        &mut next_file_idx,
        rows,
    );
}

#[allow(clippy::too_many_arguments, reason = "Recursive tree flattener state")]
fn flatten_dir_node<'a>(
    node: &DirNode<'a>,
    prefix: &str,
    collapsed: &BTreeSet<String>,
    folder_offset: u64,
    file_offset: u64,
    next_folder_idx: &mut u64,
    next_file_idx: &mut u64,
    rows: &mut Vec<CommitTreeRow<'a>>,
) {
    for (segment, child) in &node.folders {
        let path = if prefix.is_empty() {
            segment.clone()
        } else {
            format!("{prefix}/{segment}")
        };
        let is_collapsed = collapsed.contains(&path);
        let key = FOLDER_KEY_BASE
            .saturating_add(folder_offset)
            .saturating_add(*next_folder_idx);
        *next_folder_idx = next_folder_idx.saturating_add(1);
        rows.push(CommitTreeRow::Folder {
            path: path.clone(),
            key,
            collapsed: is_collapsed,
        });
        if !is_collapsed {
            flatten_dir_node(
                child,
                &path,
                collapsed,
                folder_offset,
                file_offset,
                next_folder_idx,
                next_file_idx,
                rows,
            );
        }
    }
    for (display_name, entry) in &node.files {
        let key = FILE_KEY_BASE
            .saturating_add(file_offset)
            .saturating_add(*next_file_idx);
        *next_file_idx = next_file_idx.saturating_add(1);
        rows.push(CommitTreeRow::File {
            entry,
            display_name,
            show_parent_hint: false,
            key,
        });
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

        let rows = build_tree_rows(&entries, CommitGroup::Directory, &collapsed, RootCollapse::default());
        assert_eq!(rows.len(), 2);
        assert!(matches!(
            &rows[0],
            CommitTreeRow::RootBucket { kind: RootBucketKind::Unversioned, .. }
        ));
        assert!(matches!(
            &rows[1],
            CommitTreeRow::Folder {
                path,
                collapsed: true,
                key,
            } if path == "src" && *key == FOLDER_KEY_BASE + UNVERSIONED_FOLDER_OFFSET
        ));

        let only_child_collapsed: BTreeSet<String> =
            ["src/ui"].into_iter().map(str::to_owned).collect();
        let expanded_root =
            build_tree_rows(&entries, CommitGroup::Directory, &only_child_collapsed, RootCollapse::default());
        assert_eq!(expanded_root.len(), 3);
        assert!(matches!(
            &expanded_root[1],
            CommitTreeRow::Folder { path, collapsed: false, .. } if path == "src"
        ));
        assert!(matches!(
            &expanded_root[2],
            CommitTreeRow::Folder { path, collapsed: true, .. } if path == "src/ui"
        ));
    }

    #[test]
    fn large_directory_tree_assigns_disjoint_unique_keys() {
        let paths: Vec<String> = (0..120)
            .map(|idx| format!("dir_{idx:03}/file.rs"))
            .collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let entries = untracked_entries(&refs);
        let rows = build_tree_rows(&entries, CommitGroup::Directory, &BTreeSet::new(), RootCollapse::default());
        assert_eq!(rows.len(), 241);

        let mut seen = BTreeSet::new();
        for row in rows {
            let key = match row {
                CommitTreeRow::RootBucket { key, .. } => key,
                CommitTreeRow::Folder { key, .. } => key,
                CommitTreeRow::File { key, .. } => key,
                CommitTreeRow::StatusHeader { key, .. } => key,
            };
            assert!(seen.insert(key), "duplicate node key detected: {key:#x}");
        }
    }

    #[test]
    fn commit_tree_viewport_bounds_over_512_changed_files() {
        let paths: Vec<String> = (0..600).map(|idx| format!("file_{idx:04}.rs")).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let entries = untracked_entries(&refs);
        let rows = build_tree_rows(&entries, CommitGroup::Flat, &BTreeSet::new(), RootCollapse::default());
        assert_eq!(rows.len(), 601);

        let vp = ListViewport::new(595, 24, 2, rows.len());
        assert_eq!(vp.first_visible, 577);
        let range = vp.visible_range();
        assert_eq!(range.len(), 24);
        assert!(vp.scrollbar_thumb(24.0 * COMMIT_ROW_HEIGHT_PX).is_some());
    }
}
