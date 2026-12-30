// @author kongweiguang

//! Unit tests for single-child directory compaction inside `build_commit_file_tree`.

use std::collections::BTreeSet;

use super::{CommitChangedFile, build_commit_file_tree, compute_diffstat_bars};

fn file(path: &str, added: u64, removed: u64) -> CommitChangedFile {
    CommitChangedFile {
        path: path.to_owned(),
        old_path: None,
        status: "M".to_owned(),
        added,
        removed,
        binary: false,
        bars: compute_diffstat_bars(added, removed),
    }
}

#[test]
fn compacts_single_child_intermediate_directory_chain() {
    let files = vec![
        file("apps/kode/src/workbench_app/a.rs", 3, 1),
        file("apps/kode/src/workbench_app/b.rs", 2, 0),
    ];
    let tree = build_commit_file_tree(&files, &BTreeSet::new());
    assert_eq!(tree.len(), 3);
    assert!(tree[0].is_dir);
    assert_eq!(tree[0].path, "apps/kode/src/workbench_app");
    assert_eq!(tree[0].label, "apps/kode/src/workbench_app");
    assert_eq!(tree[0].depth, 0);
    assert!(!tree[0].collapsed);
    assert_eq!(tree[1].label, "a.rs");
    assert_eq!(tree[1].depth, 1);
    assert_eq!(tree[2].label, "b.rs");
    assert_eq!(tree[2].depth, 1);
}

#[test]
fn collapsed_ancestor_stops_compaction_and_hides_descendants() {
    let files = vec![
        file("apps/kode/src/workbench_app/a.rs", 3, 1),
        file("apps/kode/src/workbench_app/b.rs", 2, 0),
    ];
    let mut collapsed = BTreeSet::new();
    collapsed.insert("apps".to_owned());
    let tree = build_commit_file_tree(&files, &collapsed);
    assert_eq!(tree.len(), 1);
    assert!(tree[0].is_dir);
    assert_eq!(tree[0].path, "apps");
    assert_eq!(tree[0].label, "apps");
    assert!(tree[0].collapsed);
}

#[test]
fn collapsed_mid_chain_directory_compacts_only_up_to_collapsed_node() {
    let files = vec![file("apps/kode/src/workbench_app/a.rs", 1, 0)];
    let mut collapsed = BTreeSet::new();
    collapsed.insert("apps/kode".to_owned());
    let tree = build_commit_file_tree(&files, &collapsed);
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].path, "apps/kode");
    assert_eq!(tree[0].label, "apps/kode");
    assert!(tree[0].collapsed);
}

#[test]
fn stops_compaction_at_branching_or_file_containing_directories() {
    let files = vec![
        file("a/b/c.rs", 1, 0),
        file("a/d/e.rs", 1, 0),
        file("x/y/z.rs", 1, 0),
        file("x/root.rs", 1, 0),
    ];
    let tree = build_commit_file_tree(&files, &BTreeSet::new());
    let labels: Vec<(&str, usize, bool)> = tree
        .iter()
        .map(|n| (n.label.as_str(), n.depth, n.is_dir))
        .collect();
    assert_eq!(
        labels,
        vec![
            ("a", 0, true),
            ("b", 1, true),
            ("c.rs", 2, false),
            ("d", 1, true),
            ("e.rs", 2, false),
            ("x", 0, true),
            ("y", 1, true),
            ("z.rs", 2, false),
            ("root.rs", 1, false),
        ]
    );
}

#[test]
fn parse_numstat_z_handles_text_binary_and_rename_entries() {
    use std::collections::BTreeMap;
    use super::{DiffstatBlock, parse_numstat_z, parse_status_map_z};

    let status_raw = b"M\0src/app.rs\0A\0assets/logo.png\0R100\0old/name.rs\0new/name.rs\0";
    let status_map = parse_status_map_z(status_raw);
    let numstat_raw = b"12\t3\tsrc/app.rs\0-\t-\tassets/logo.png\x004\t1\t\0old/name.rs\0new/name.rs\0";
    let files = parse_numstat_z(numstat_raw, &status_map);
    assert_eq!(files.len(), 3);

    assert_eq!(files[0].path, "src/app.rs");
    assert_eq!(files[0].status, "M");
    assert!(!files[0].binary);
    assert_eq!((files[0].added, files[0].removed), (12, 3));
    assert_eq!(
        files[0].bars,
        [
            DiffstatBlock::Added,
            DiffstatBlock::Added,
            DiffstatBlock::Added,
            DiffstatBlock::Added,
            DiffstatBlock::Deleted,
        ]
    );

    assert_eq!(files[1].path, "assets/logo.png");
    assert_eq!(files[1].status, "A");
    assert!(files[1].binary);
    assert_eq!((files[1].added, files[1].removed), (0, 0));

    assert_eq!(files[2].path, "new/name.rs");
    assert_eq!(files[2].old_path.as_deref(), Some("old/name.rs"));
    assert_eq!(files[2].status, "R");
    assert_eq!((files[2].added, files[2].removed), (4, 1));
    assert!(parse_numstat_z(b"", &BTreeMap::new()).is_empty());
}

#[test]
fn parse_containing_branches_filters_symbolic_head_and_deduplicates() {
    let raw = "HEAD\nmain\norigin/HEAD\norigin/main\nmain\n(HEAD detached at 1234567)\nfeat/a\n";
    let branches = super::parse_containing_branches(raw);
    assert_eq!(branches, vec!["main", "origin/main", "feat/a"]);
}
