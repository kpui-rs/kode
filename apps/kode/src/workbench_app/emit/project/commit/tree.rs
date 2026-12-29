// @author kongweiguang

//! Tri-state checkbox change tree for `Status`, `Directory`, and `Flat` groupings.

use crate::icons::KodeIcon;
use std::collections::{BTreeMap, BTreeSet};

#[path = "tree_nav.rs"]
pub(crate) mod nav;

use kode_core::workspace::GitFileStatus;
use kode_git::{ChangeTreeEntry, FolderStateSummary, StageCheckState};
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, git_style};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::{CommitGroup, ListViewport};

/// Disjoint `LocalNodeKey` namespaces preventing collisions across headers, folders, and files.
const STATUS_HEADER_KEY_BASE: u64 = 0x0100_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const FOLDER_KEY_BASE: u64 = 0x1000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const FILE_KEY_BASE: u64 = 0x2000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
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
    match group {
        CommitGroup::Flat => entries.len(),
        CommitGroup::Status => build_status_rows(entries).len(),
        CommitGroup::Directory => build_dir_tree_rows(entries, collapsed).len(),
    }
}

/// One flattened row emitted through the shared bounded `ListViewport`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CommitTreeRow<'a> {
    StatusHeader {
        title: &'static str,
        count: usize,
        key: u64,
    },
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

/// Emits the live tri-state change tree in bounded `O(viewport)` time without touching Git index.
pub(super) fn emit_tree(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let entries = &context.view.commit_entries;
    if entries.is_empty() {
        let empty = tr("git-commit-no-changes");
        writer.text_styled(node.child(1), context.styles.text.dim, &empty);
        return;
    }
    let rows = match context.shell.commit_group {
        CommitGroup::Flat => build_flat_rows(entries),
        CommitGroup::Status => build_status_rows(entries),
        CommitGroup::Directory => {
            build_dir_tree_rows(entries, &context.shell.commit_collapsed_folders)
        }
    };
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

    for row in &rows[range] {
        match row {
            CommitTreeRow::StatusHeader { title, count, key } => {
                let header = node.child(*key);
                let label = format!("{} ({count})", tr(title));
                writer.container(header, context.styles.shell.dock.tree_row, |writer| {
                    writer.text_styled(header.child(1), context.styles.text.dim, &label);
                });
            }
            CommitTreeRow::Folder {
                path,
                key,
                collapsed,
            } => {
                let summary = context
                    .view
                    .commit_folders
                    .get(path)
                    .copied()
                    .unwrap_or_default();
                emit_folder_row(writer, context, node.child(*key), path, summary, *collapsed);
            }
            CommitTreeRow::File {
                entry,
                display_name,
                key,
            } => emit_file_row(writer, context, node.child(*key), entry, display_name),
        }
    }
    if has_scroll {
        writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
        writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
        writer.end();
        writer.end();
    }
}

/// Flattens changed files directly with individual tri-state checkboxes.
fn build_flat_rows(entries: &[ChangeTreeEntry]) -> Vec<CommitTreeRow<'_>> {
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| CommitTreeRow::File {
            entry,
            display_name: entry.path(),
            key: FILE_KEY_BASE.saturating_add(index as u64),
        })
        .collect()
}

/// Flattens changed files grouped by staged/unstaged/conflict bucket without mutating index state.
fn build_status_rows(entries: &[ChangeTreeEntry]) -> Vec<CommitTreeRow<'_>> {
    let groups = [
        ("git-commit-group-staged", StageCheckState::FullyStaged),
        ("git-commit-group-partial", StageCheckState::PartiallyStaged),
        ("git-commit-group-conflict", StageCheckState::Conflict),
        ("git-commit-group-unstaged", StageCheckState::Unstaged),
    ];
    let mut rows = Vec::with_capacity(entries.len() + groups.len());
    let mut file_index = 0_u64;
    for (group_index, (title, target_state)) in groups.into_iter().enumerate() {
        let bucket: Vec<&ChangeTreeEntry> = entries
            .iter()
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
                key: FILE_KEY_BASE.saturating_add(file_index),
            });
            file_index = file_index.saturating_add(1);
        }
    }
    rows
}

/// Builds visible directory rows top-down so collapsing an ancestor keeps the ancestor row visible.
fn build_dir_tree_rows<'a>(
    entries: &'a [ChangeTreeEntry],
    collapsed: &BTreeSet<String>,
) -> Vec<CommitTreeRow<'a>> {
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
    rows: &mut Vec<CommitTreeRow<'a>>,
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
                next_folder_idx,
                next_file_idx,
                rows,
            );
        }
    }
    for (display_name, entry) in &node.files {
        let key = FILE_KEY_BASE.saturating_add(*next_file_idx);
        *next_file_idx = next_file_idx.saturating_add(1);
        rows.push(CommitTreeRow::File {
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
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    let state = summary.state();
    let check_style = checkbox_style(context, state);
    let title = format!("{folder} ({})", summary.total());
    writer.container(row, context.styles.shell.dock.tree_row, |writer| {
        writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
        writer.on_click(context.routes.toggle_commit_folder.bind(folder_id));
        writer.icon_source(row.child(2), chevron.source(), context.styles.text.muted);
        writer.end();

        writer.begin_container(row.child(3), context.styles.shell.frame.topbar_group);
        if state != StageCheckState::Conflict {
            writer.on_click(context.routes.toggle_stage_folder.bind(folder_id));
        }
        writer.text_static(row.child(4), check_style, state.glyph());
        writer.end();

        writer.icon_source(
            row.child(5),
            KodeIcon::Folder.source(),
            context.styles.text.muted,
        );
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
    let stage_lbl = tr("git-tree-stage-toggle");
    let open_lbl = tr("git-tree-open-file");
    let gitignore_lbl = tr("git-tree-gitignore");
    let discard_lbl = tr("git-tree-discard");
    let selected = context.shell.commit_drawers.tree_nav.selected_path() == Some(entry.path());
    let name_style = if selected { context.styles.text.accent } else { context.styles.text.body };
    writer.container(row, context.styles.shell.dock.tree_row, |writer| {
        writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
        writer.on_click(context.routes.toggle_stage_file.bind(path_id));
        writer.a11y(kpui::prelude::SemanticRole::Button, &stage_lbl);
        writer.text_static(row.child(2), check_style, state.glyph());
        writer.end();

        writer.begin_container(row.child(3), context.styles.shell.frame.topbar_group);
        // G-CMT-01: primary click opens Diff viewer; F4 quick button opens editable source.
        writer.on_click(
            context
                .routes
                .commit_e2
                .bind(super::actions::CommitE2Msg::OpenDiff(path_id).encode()),
        );
        writer.icon_source(
            row.child(4),
            KodeIcon::File.source(),
            context.styles.text.muted,
        );
        writer.text_styled(row.child(5), name_style, display_name);
        writer.end();

        writer.text_static(row.child(6), git_style(context, status), entry.badge());
        super::super::super::common::icon_button_a11y(
            writer,
            row.child(8),
            context.styles.shell.git_diff.diff_icon_btn,
            KodeIcon::File,
            context.styles.text.dim,
            context.routes.open_file.bind(path_id),
            (kpui::prelude::SemanticRole::Button, &open_lbl),
        );
        if entry.is_untracked() {
            super::super::super::common::icon_button_a11y(
                writer,
                row.child(9),
                context.styles.shell.git_diff.diff_icon_btn,
                KodeIcon::Plus,
                context.styles.text.dim,
                context
                    .routes
                    .commit_e2
                    .bind(super::actions::CommitE2Msg::AddToGitignore(path_id).encode()),
                (kpui::prelude::SemanticRole::Button, &gitignore_lbl),
            );
        }
        if state != StageCheckState::Conflict {
            super::super::super::common::icon_button_a11y(
                writer,
                row.child(7),
                context.styles.shell.git_diff.diff_icon_btn,
                KodeIcon::Trash,
                context.styles.text.muted,
                context.routes.extra_w9.commit_discard_file.bind(path_id),
                (kpui::prelude::SemanticRole::Button, &discard_lbl),
            );
        }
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
            CommitTreeRow::Folder {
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
            CommitTreeRow::Folder { path, collapsed: false, .. } if path == "src"
        ));
        assert!(matches!(
            &expanded_root[1],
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
        let rows = build_dir_tree_rows(&entries, &BTreeSet::new());
        assert_eq!(rows.len(), 240);

        let mut seen = BTreeSet::new();
        for row in rows {
            let key = match row {
                CommitTreeRow::Folder { key, .. } => {
                    assert!((FOLDER_KEY_BASE..FILE_KEY_BASE).contains(&key));
                    key
                }
                CommitTreeRow::File { key, .. } => {
                    assert!(key >= FILE_KEY_BASE);
                    key
                }
                CommitTreeRow::StatusHeader { key, .. } => {
                    assert!((STATUS_HEADER_KEY_BASE..FOLDER_KEY_BASE).contains(&key));
                    key
                }
            };
            assert!(seen.insert(key), "duplicate node key detected: {key:#x}");
        }
    }

    #[test]
    fn commit_tree_viewport_bounds_over_512_changed_files() {
        let paths: Vec<String> = (0..600).map(|idx| format!("file_{idx:04}.rs")).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let entries = untracked_entries(&refs);
        let rows = build_flat_rows(&entries);
        assert_eq!(rows.len(), 600);

        let vp = ListViewport::new(595, 24, 2, rows.len());
        assert_eq!(vp.first_visible, 576);
        let range = vp.visible_range();
        assert_eq!(range.len(), 24);
        assert!(vp.scrollbar_thumb(24.0 * COMMIT_ROW_HEIGHT_PX).is_some());
    }
}
