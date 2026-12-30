// @author kongweiguang
#![deny(unsafe_code)]

//! Hierarchical tri-state change tree with single-child directory compaction for `Directory`
//! and `Flat` / `Status` modes.

use std::collections::{BTreeMap, BTreeSet};

#[path = "tree_nav.rs"]
pub(crate) mod nav;

use kode_git::{ChangeTreeEntry, StageCheckState};
use kpui::prelude::{NodeKey, SlotWriter};

use super::actions::CommitE2Msg;
use super::tree_rows::{FolderRowSpec, RootBucketSpec, emit_file_row, emit_folder_row, emit_root_bucket_row};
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

/// Counts the exact flattened commit-tree rows for the active grouping mode, staging mode, and collapse set.
pub(crate) fn commit_tree_row_count(
    entries: &[ChangeTreeEntry],
    group: CommitGroup,
    collapsed: &BTreeSet<String>,
    staging_mode: bool,
) -> usize {
    if entries.is_empty() {
        return 0;
    }
    build_tree_rows(entries, group, collapsed, RootCollapse::default(), staging_mode).len()
}

/// Drops redundant `Unstaged` subheaders in Changelist mode so single-repo matches multi-repo tree.
const fn effective_commit_group(group: CommitGroup, staging_mode: bool) -> CommitGroup {
    if matches!(group, CommitGroup::Status) && !staging_mode {
        CommitGroup::Directory
    } else {
        group
    }
}

/// Collapse flags for the top-level Commit buckets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RootCollapse {
    changes: bool,
    unversioned: bool,
}

/// Identifies the two independent Commit top-level root groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RootBucketKind {
    Changes,
    Unversioned,
}

/// One flattened row emitted through the shared bounded `ListViewport`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CommitTreeRow<'a> {
    RootBucket { kind: RootBucketKind, summary: BucketSummary, collapsed: bool, key: u64 },
    StatusHeader { title: &'static str, count: usize, key: u64 },
    Folder { path: String, display_label: String, depth: u16, key: u64, collapsed: bool },
    File { entry: &'a ChangeTreeEntry, display_name: &'a str, depth: u16, key: u64 },
}

/// Internal ancestor tree node keyed by directory segment path.
#[derive(Default)]
struct DirNode<'a> {
    folders: BTreeMap<String, Self>,
    files: Vec<(&'a str, &'a ChangeTreeEntry)>,
}

/// Builds a compacted directory-tree row list for any slice of entries (reused by multi-repo tree).
pub(super) fn build_compacted_dir_rows<'a>(
    entries: &[&'a ChangeTreeEntry],
    collapsed: &BTreeSet<String>,
    folder_offset: u64,
    file_offset: u64,
    base_depth: u16,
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
    flatten_compacted_dir_node(
        &root,
        "",
        base_depth,
        collapsed,
        folder_offset,
        file_offset,
        &mut next_folder_idx,
        &mut next_file_idx,
        rows,
    );
}

/// Collapses single-child intermediate folders (`src -> main -> java` => `src/main/java`).
fn compact_chain<'a, 'b>(
    segment: &str,
    node: &'b DirNode<'a>,
    prefix: &str,
) -> (String, String, &'b DirNode<'a>) {
    let mut label = segment.to_owned();
    let mut full_path = if prefix.is_empty() {
        segment.to_owned()
    } else {
        format!("{prefix}/{segment}")
    };
    let mut current = node;
    while current.files.is_empty() && current.folders.len() == 1 {
        let Some((child_seg, child_node)) = current.folders.iter().next() else {
            break;
        };
        label.push('/');
        label.push_str(child_seg);
        full_path.push('/');
        full_path.push_str(child_seg);
        current = child_node;
    }
    (full_path, label, current)
}

#[allow(clippy::too_many_arguments, reason = "Recursive tree flattener state")]
fn flatten_compacted_dir_node<'a>(
    node: &DirNode<'a>,
    prefix: &str,
    depth: u16,
    collapsed: &BTreeSet<String>,
    folder_offset: u64,
    file_offset: u64,
    next_folder_idx: &mut u64,
    next_file_idx: &mut u64,
    rows: &mut Vec<CommitTreeRow<'a>>,
) {
    for (segment, child) in &node.folders {
        let (path, display_label, target) = compact_chain(segment, child, prefix);
        let is_collapsed = collapsed.contains(&path);
        let key = FOLDER_KEY_BASE
            .saturating_add(folder_offset)
            .saturating_add(*next_folder_idx);
        *next_folder_idx = next_folder_idx.saturating_add(1);
        rows.push(CommitTreeRow::Folder {
            path: path.clone(),
            display_label,
            depth,
            key,
            collapsed: is_collapsed,
        });
        if !is_collapsed {
            flatten_compacted_dir_node(
                target,
                &path,
                depth.saturating_add(1),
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
            depth,
            key,
        });
    }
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

/// Builds the full visible row list split cleanly into `Changes` and `Unversioned Files`.
fn build_tree_rows<'a>(
    entries: &'a [ChangeTreeEntry],
    group: CommitGroup,
    collapsed: &BTreeSet<String>,
    roots: RootCollapse,
    staging_mode: bool,
) -> Vec<CommitTreeRow<'a>> {
    let effective_group = effective_commit_group(group, staging_mode);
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
            append_bucket_rows(&changes, effective_group, collapsed, 0, 0, &mut rows);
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
            match effective_group {
                CommitGroup::Directory => build_compacted_dir_rows(
                    &unversioned,
                    collapsed,
                    UNVERSIONED_FOLDER_OFFSET,
                    UNVERSIONED_FILE_OFFSET,
                    1,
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
        CommitGroup::Directory => {
            build_compacted_dir_rows(bucket, collapsed, folder_offset, file_offset, 1, rows);
        }
    }
}

/// Emits the live hierarchical tri-state change tree in bounded `O(viewport)` time.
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
    let no_file_selected = drawers.tree_nav.selected_path().is_none();
    let staging_mode = context.shell.commit_composer.mode == kode_git::CommitPanelMode::Staging;
    let rows = build_tree_rows(
        entries,
        context.shell.commit_group,
        &context.shell.commit_collapsed_folders,
        RootCollapse {
            changes: drawers.changes_root_collapsed,
            unversioned: drawers.unversioned_root_collapsed,
        },
        staging_mode,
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

    let mut first_root = true;
    for row in &rows[range] {
        let selected = matches!(row, CommitTreeRow::RootBucket { .. }) && first_root && no_file_selected;
        if matches!(row, CommitTreeRow::RootBucket { .. }) {
            first_root = false;
        }
        emit_single_tree_row(writer, context, node, row, selected);
    }
    if has_scroll {
        writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
        writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
        writer.end();
        writer.end();
    }
}

fn emit_single_tree_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    row: &CommitTreeRow<'_>,
    selected: bool,
) {
    let e2 = &context.routes.commit_e2;
    match row {
        CommitTreeRow::RootBucket { kind, summary, collapsed, key } => {
            let (label, toggle_collapse, toggle_stage) = match kind {
                RootBucketKind::Changes => (
                    tr("git-commit-bucket-changes"),
                    e2.bind(CommitE2Msg::ToggleChangesRoot.encode()),
                    e2.bind(CommitE2Msg::ToggleStageChangesRoot.encode()),
                ),
                RootBucketKind::Unversioned => (
                    tr("git-commit-bucket-unversioned"),
                    e2.bind(CommitE2Msg::ToggleUnversionedRoot.encode()),
                    e2.bind(CommitE2Msg::ToggleStageUnversionedRoot.encode()),
                ),
            };
            emit_root_bucket_row(
                writer, context, node.child(*key),
                RootBucketSpec { label: &label, summary: *summary, collapsed: *collapsed, selected, toggle_collapse, toggle_stage },
            );
        }
        CommitTreeRow::StatusHeader { title, count, key } => {
            let header = node.child(*key);
            let label = format!("{} ({count})", tr(title));
            writer.container(header, context.styles.shell.dock.tree_row, |writer| {
                writer.text_styled(header.child(1), context.styles.text.dim, &label);
            });
        }
        CommitTreeRow::Folder { path, display_label, depth, key, collapsed } => {
            let raw = context.view.commit_folders.get(path).copied().unwrap_or_default();
            emit_folder_row(
                writer, context, node.child(*key),
                FolderRowSpec {
                    folder: path, display_label,
                    summary: BucketSummary { total: raw.total(), state: raw.state() },
                    collapsed: *collapsed, indent_px: f32::from(*depth) * 16.0,
                },
            );
        }
        CommitTreeRow::File { entry, display_name, depth, key } => {
            emit_file_row(writer, context, node.child(*key), entry, display_name, f32::from(*depth) * 16.0);
        }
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
            depth: 1,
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
                depth: 1,
                key: FILE_KEY_BASE
                    .saturating_add(file_offset)
                    .saturating_add(file_index),
            });
            file_index = file_index.saturating_add(1);
        }
    }
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
