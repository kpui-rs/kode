// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for hierarchical Commit tree compaction, collapse retention, unique keys, and viewport bounds.

use std::collections::BTreeSet;

use kode_git::{ChangeTreeEntry, GitStatusEntry, build_change_entries};

use super::{
    COMMIT_ROW_HEIGHT_PX, CommitTreeRow, RootBucketKind, RootCollapse, build_tree_rows,
};
use crate::workbench_app::shell_state::{CommitGroup, ListViewport};

fn untracked_entries(paths: &[&str]) -> Vec<ChangeTreeEntry> {
    let status_entries: Vec<GitStatusEntry> = paths
        .iter()
        .map(|path| GitStatusEntry::Untracked(path.as_bytes().to_vec()))
        .collect();
    build_change_entries(&status_entries)
}

#[test]
fn single_child_directories_compact_cleanly() {
    let entries = untracked_entries(&["src/main/java/io/StoreContract.java"]);
    let rows = build_tree_rows(&entries, CommitGroup::Directory, &BTreeSet::new(), RootCollapse::default());
    assert_eq!(rows.len(), 3);
    assert!(matches!(&rows[0], CommitTreeRow::RootBucket { kind: RootBucketKind::Unversioned, .. }));
    assert!(matches!(
        &rows[1],
        CommitTreeRow::Folder { path, display_label, depth: 1, .. }
            if path == "src/main/java/io" && display_label == "src/main/java/io"
    ));
    assert!(matches!(
        &rows[2],
        CommitTreeRow::File { display_name, depth: 2, .. } if *display_name == "StoreContract.java"
    ));
}

#[test]
fn collapse_all_keeps_compacted_root_folder_visible() {
    let entries = untracked_entries(&["src/ui/a.rs"]);
    let collapsed: BTreeSet<String> = ["src/ui"].into_iter().map(str::to_owned).collect();
    let rows = build_tree_rows(&entries, CommitGroup::Directory, &collapsed, RootCollapse::default());
    assert_eq!(rows.len(), 2);
    assert!(matches!(&rows[1], CommitTreeRow::Folder { path, collapsed: true, .. } if path == "src/ui"));
}

#[test]
fn large_directory_tree_assigns_disjoint_unique_keys() {
    let paths: Vec<String> = (0..120).map(|idx| format!("dir_{idx:03}/file.rs")).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let entries = untracked_entries(&refs);
    let rows = build_tree_rows(&entries, CommitGroup::Directory, &BTreeSet::new(), RootCollapse::default());
    assert_eq!(rows.len(), 241);
    let mut seen = BTreeSet::new();
    for row in rows {
        let key = match row {
            CommitTreeRow::RootBucket { key, .. }
            | CommitTreeRow::Folder { key, .. }
            | CommitTreeRow::File { key, .. }
            | CommitTreeRow::StatusHeader { key, .. } => key,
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
    assert_eq!(vp.visible_range().len(), 24);
    assert!(vp.scrollbar_thumb(24.0 * COMMIT_ROW_HEIGHT_PX).is_some());
}
