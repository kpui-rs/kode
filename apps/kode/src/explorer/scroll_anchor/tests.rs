// @author kongweiguang
#![deny(unsafe_code)]

use super::*;
use kode_core::workspace::{FsEntry, GitFileStatus, WorkspaceFs, WorkspaceTree};
use std::io;
use std::sync::Arc;

/// Creates explicit identities so tests can distinguish path matching from key matching.
fn row(id: u64, path: &str, directory: bool) -> ExplorerRow {
    ExplorerRow {
        key: RowKey::new(id).unwrap_or_else(|| panic!("nonzero key")),
        path: path.to_owned(),
        label: path.rsplit('/').next().unwrap_or(path).to_owned(),
        depth: path.bytes().filter(|byte| *byte == b'/').count() as u16
            + u16::from(!path.is_empty()),
        expanded: directory,
        has_children: directory,
        status: GitFileStatus::Clean,
        badge: None,
        selected: false,
        dirty_descendant: false,
    }
}

#[test]
fn exact_identity_survives_insertions_above_and_below() {
    let old = vec![
        row(1, "", true),
        row(2, "a", false),
        row(3, "b", false),
        row(4, "c", false),
        row(5, "d", false),
    ];
    let anchor = ExplorerScrollAnchor::capture(&old, 2, 4.0, 20.0, 1);
    let new = vec![
        row(1, "", true),
        row(6, "new", false),
        row(2, "a", false),
        row(3, "b", false),
        row(7, "more", false),
        row(4, "c", false),
        row(5, "d", false),
    ];
    assert_eq!(anchor.resolve(&new, true, 20.0, 2), (3, 4.0));
}

#[test]
fn hidden_paths_choose_nearest_visible_ancestor_and_deleted_paths_choose_previous() {
    let old = vec![
        row(1, "", true),
        row(2, "src", true),
        row(3, "src/lib", true),
        row(4, "src/lib/a.rs", false),
        row(5, "other", false),
        row(6, "z", false),
    ];
    let anchor = ExplorerScrollAnchor::capture(&old, 3, 2.0, 20.0, 1);
    let filtered = vec![
        row(1, "", true),
        row(2, "src", true),
        row(5, "other", false),
        row(6, "z", false),
    ];
    assert_eq!(anchor.resolve(&filtered, true, 20.0, 1), (1, 2.0));
    let deleted = vec![
        row(1, "", true),
        row(2, "src", true),
        row(3, "src/lib", true),
        row(5, "other", false),
        row(6, "z", false),
    ];
    assert_eq!(anchor.resolve(&deleted, false, 20.0, 1), (2, 2.0));
    assert_eq!(anchor.resolve(&deleted, false, 20.0, 20), (0, 0.0));
}

#[test]
fn merged_and_split_chains_keep_the_closest_visible_path() {
    let old = vec![
        row(1, "", true),
        row(2, "src", true),
        row(3, "src/main", true),
        row(4, "other", false),
        row(5, "z", false),
    ];
    let anchor = ExplorerScrollAnchor::capture(&old, 1, 0.0, 20.0, 1);
    let merged = vec![
        row(1, "", true),
        row(3, "src/main", true),
        row(4, "other", false),
        row(5, "z", false),
    ];
    assert_eq!(anchor.resolve(&merged, true, 20.0, 1).0, 1);
    let deep = vec![
        row(1, "", true),
        row(7, "src/main/java", true),
        row(4, "other", false),
        row(5, "z", false),
    ];
    let anchor = ExplorerScrollAnchor::capture(&deep, 1, 0.0, 20.0, 1);
    let split = vec![
        row(1, "", true),
        row(2, "src", true),
        row(3, "src/main", true),
        row(7, "src/main/java", true),
        row(4, "other", false),
        row(5, "z", false),
    ];
    assert_eq!(anchor.resolve(&split, true, 20.0, 1).0, 3);
    let hidden_deep = vec![
        row(1, "", true),
        row(2, "src", true),
        row(3, "src/main", true),
        row(4, "other", false),
        row(5, "z", false),
    ];
    assert_eq!(anchor.resolve(&hidden_deep, true, 20.0, 1).0, 2);
}

#[test]
fn changed_row_height_scales_and_clamps_fractional_offset() {
    let rows = vec![
        row(1, "", true),
        row(2, "a", false),
        row(3, "b", false),
        row(4, "c", false),
    ];
    let anchor = ExplorerScrollAnchor::capture(&rows, 1, 5.0, 20.0, 1);
    assert_eq!(anchor.resolve(&rows, true, 30.0, 1), (1, 7.5));
    let clamped = ExplorerScrollAnchor::capture(&rows, 1, 100.0, 20.0, 1);
    assert!(clamped.intra_row_offset_px < 20.0);
}

#[derive(Debug)]
struct ChainFs;

impl WorkspaceFs for ChainFs {
    /// Provides a deterministic expanded directory chain with a registered leaf identity.
    fn read_dir(&self, path: &str) -> io::Result<Vec<FsEntry>> {
        Ok(match path {
            "" => vec![
                FsEntry::new("src", true, 0),
                FsEntry::new("other", false, 0),
            ],
            "src" => vec![FsEntry::new("main", true, 0)],
            "src/main" => vec![FsEntry::new("java", true, 0)],
            "src/main/java" => vec![FsEntry::new("App.java", false, 1)],
            _ => Vec::new(),
        })
    }

    /// Treats every optional metadata file as absent.
    fn read_file(&self, _: &str) -> io::Result<Vec<u8>> {
        Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
    }
}

#[test]
fn compact_chain_reuses_the_registered_workspace_key() {
    let mut workspace =
        WorkspaceTree::new("repo", Arc::new(ChainFs)).unwrap_or_else(|e| panic!("{e}"));
    for dir in ["", "src", "src/main", "src/main/java"] {
        workspace.expand_dir(dir).unwrap_or_else(|e| panic!("{e}"));
    }
    let registered = workspace
        .row_key("src/main/java")
        .unwrap_or_else(|| panic!("missing key"));
    let controller = ExplorerController::mount(workspace).unwrap_or_else(|e| panic!("{e}"));
    let rows = crate::explorer::compact_tree_rows(&controller.snapshot().rows);
    let compact = rows
        .iter()
        .find(|row| row.path == "src/main/java")
        .unwrap_or_else(|| panic!("missing compact row"));
    assert_eq!(compact.label, "src/main/java");
    assert_eq!(compact.key, registered);
}

#[test]
fn rename_history_is_generation_fenced_and_rewrites_descendants() {
    let workspace = WorkspaceTree::new("repo", Arc::new(ChainFs)).unwrap_or_else(|e| panic!("{e}"));
    let mut controller = ExplorerController::mount(workspace).unwrap_or_else(|e| panic!("{e}"));
    let before = controller.index_gen();
    controller.note_path_rename("src/main", "src/new");
    assert_eq!(
        controller
            .renamed_path_since("src/main/App.java", before)
            .as_deref(),
        Some("src/new/App.java")
    );
    assert_eq!(
        controller.renamed_path_since("src/mainland/a", before),
        None
    );
    assert_eq!(
        controller.renamed_path_since("src/main/a", controller.index_gen() + 1),
        None
    );
}
