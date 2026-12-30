// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for [`WorkspaceFileIndex`] discovery, truncation, and fuzzy ranking.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{MAX_INDEX_FILES, WorkspaceFileIndex};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kode_core_file_index_{label}_{}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn empty_query_returns_alphabetical_prefix_with_empty_positions() {
    let index = WorkspaceFileIndex::from_paths(
        [
            "src/z.rs".to_owned(),
            "src/a.rs".to_owned(),
            "src/m.rs".to_owned(),
            "src\\b.rs".to_owned(),
            "./src/a.rs".to_owned(),
        ],
        7,
    );
    assert_eq!(index.workspace_gen(), 7);
    assert_eq!(index.file_count(), 4);
    assert!(!index.is_truncated());

    let matches = index.search_fuzzy("   ", 2);
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0].path, "src/a.rs");
    assert_eq!(matches[0].score, 0);
    assert!(matches[0].match_positions.is_empty());
    assert_eq!(matches[1].path, "src/b.rs");

    assert!(index.search_fuzzy("a", 0).is_empty());
    assert!(index.search_fuzzy("", 0).is_empty());
}

#[test]
fn filename_boundary_camelcase_and_consecutive_matches_rank_higher() {
    let index = WorkspaceFileIndex::from_paths(
        [
            "docs/quick_notes_archive.md".to_owned(),
            "src/QuickOpen.rs".to_owned(),
            "src/q/u/o/other.rs".to_owned(),
            "crates/app/src/main/domain/main.rs".to_owned(),
            "crates/app/src/main/helper.rs".to_owned(),
        ],
        1,
    );

    let qo = index.search_fuzzy("qo", 5);
    assert_eq!(
        qo.first().map(|m| m.path.as_str()),
        Some("src/QuickOpen.rs")
    );
    assert_eq!(qo[0].match_positions, vec![4, 9]);

    let main_matches = index.search_fuzzy("main", 5);
    assert_eq!(
        main_matches.first().map(|m| m.path.as_str()),
        Some("crates/app/src/main/domain/main.rs")
    );
    let best = &main_matches[0];
    let highlighted: String = best
        .match_positions
        .iter()
        .map(|&pos| best.path[pos..].chars().next().unwrap())
        .collect();
    assert_eq!(highlighted.to_ascii_lowercase(), "main");
    let filename_start = best.path.rfind('/').unwrap() + 1;
    assert!(
        best.match_positions
            .iter()
            .all(|&pos| pos >= filename_start)
    );
}

#[test]
fn unicode_match_positions_are_valid_utf8_byte_boundaries() {
    let index = WorkspaceFileIndex::from_paths(
        [
            "src/配置/quick_open.rs".to_owned(),
            "src/notes.rs".to_owned(),
        ],
        2,
    );
    let matches = index.search_fuzzy("置q", 5);
    assert_eq!(matches.len(), 1);
    let hit = &matches[0];
    assert_eq!(hit.path, "src/配置/quick_open.rs");
    for &pos in &hit.match_positions {
        assert!(hit.path.is_char_boundary(pos));
    }
    let extracted: String = hit
        .match_positions
        .iter()
        .map(|&pos| hit.path[pos..].chars().next().unwrap())
        .collect();
    assert_eq!(extracted, "置q");
}

#[test]
fn from_paths_enforces_max_index_files_truncation_cap() {
    let paths = (0..=(MAX_INDEX_FILES + 5)).map(|i| format!("dir/file_{i:06}.rs"));
    let index = WorkspaceFileIndex::from_paths(paths, 99);
    assert_eq!(index.file_count(), MAX_INDEX_FILES);
    assert!(index.is_truncated());
    assert_eq!(index.workspace_gen(), 99);
}

#[test]
fn from_root_respects_gitignore_and_skips_default_dirs() {
    let dir = TempDir::new("gitignore");
    fs::write(dir.path.join(".gitignore"), "*.log\nignored_dir/\n").unwrap();
    fs::create_dir_all(dir.path.join("src")).unwrap();
    fs::create_dir_all(dir.path.join("target/debug")).unwrap();
    fs::create_dir_all(dir.path.join("node_modules/pkg")).unwrap();
    fs::create_dir_all(dir.path.join(".git/objects")).unwrap();
    fs::create_dir_all(dir.path.join("ignored_dir")).unwrap();

    fs::write(dir.path.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(dir.path.join("app.log"), "noise\n").unwrap();
    fs::write(dir.path.join("target/debug/bin.rs"), "skip\n").unwrap();
    fs::write(dir.path.join("node_modules/pkg/index.js"), "skip\n").unwrap();
    fs::write(dir.path.join(".git/objects/ab"), "skip\n").unwrap();
    fs::write(dir.path.join("ignored_dir/secret.rs"), "skip\n").unwrap();

    let index = WorkspaceFileIndex::from_root(&dir.path, 42);
    assert_eq!(index.workspace_gen(), 42);
    assert!(!index.is_truncated());
    let paths: Vec<String> = index
        .search_fuzzy("", 50)
        .into_iter()
        .map(|m| m.path)
        .collect();
    assert!(paths.contains(&"src/main.rs".to_owned()));
    assert!(!paths.iter().any(|p| p.ends_with(".log")));
    assert!(!paths.iter().any(|p| p.starts_with("target/")));
    assert!(!paths.iter().any(|p| p.starts_with("node_modules/")));
    assert!(!paths.iter().any(|p| p.starts_with(".git/")));
    assert!(!paths.iter().any(|p| p.starts_with("ignored_dir/")));
}

#[test]
fn fuzzy_search_handles_path_slash_queries_and_deterministic_ties() {
    let index = WorkspaceFileIndex::from_paths(
        [
            "b/item.rs".to_owned(),
            "a/item.rs".to_owned(),
            "c/other.rs".to_owned(),
        ],
        3,
    );
    let tied = index.search_fuzzy("item.rs", 10);
    assert_eq!(tied.len(), 2);
    assert_eq!(tied[0].score, tied[1].score);
    assert_eq!(tied[0].path, "a/item.rs");
    assert_eq!(tied[1].path, "b/item.rs");

    let slash_query = index.search_fuzzy("b/it", 10);
    assert_eq!(slash_query.len(), 1);
    assert_eq!(slash_query[0].path, "b/item.rs");
}

#[test]
fn from_root_prunes_worktrees_build_outputs_and_ignored_subtrees_before_descent() {
    let dir = TempDir::new("prune_monorepo");
    fs::write(dir.path.join(".gitignore"), "huge_ignored/\n*.tmp\n").unwrap();
    for rel in [
        "src",
        "target/debug/deps",
        "node_modules/pkg",
        "dist/assets",
        "build/out",
        ".wt-feature-branch/src",
        "huge_ignored/nested/deep",
        ".git/objects/00",
    ] {
        fs::create_dir_all(dir.path.join(rel)).unwrap();
    }
    fs::write(dir.path.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    fs::write(dir.path.join("temp.tmp"), "skip\n").unwrap();
    fs::write(dir.path.join("target/debug/deps/lib.rlib"), "skip\n").unwrap();
    fs::write(dir.path.join("node_modules/pkg/index.js"), "skip\n").unwrap();
    fs::write(dir.path.join("dist/assets/app.js"), "skip\n").unwrap();
    fs::write(dir.path.join("build/out/bundle.js"), "skip\n").unwrap();
    fs::write(dir.path.join(".wt-feature-branch/src/dup.rs"), "skip\n").unwrap();
    fs::write(dir.path.join(".git/objects/00/blob"), "skip\n").unwrap();
    for i in 0..64 {
        fs::write(
            dir.path.join(format!("huge_ignored/nested/deep/file_{i}.rs")),
            "skip\n",
        )
        .unwrap();
    }

    assert!(super::is_pruned_walk_dir(".git"));
    assert!(super::is_pruned_walk_dir("target"));
    assert!(super::is_pruned_walk_dir("node_modules"));
    assert!(super::is_pruned_walk_dir("dist"));
    assert!(super::is_pruned_walk_dir("build"));
    assert!(super::is_pruned_walk_dir(".wt-kode-w46-polish"));
    assert!(!super::is_pruned_walk_dir("src"));

    let index = WorkspaceFileIndex::from_root(&dir.path, 7);
    let paths: Vec<String> = index
        .search_fuzzy("", 50)
        .into_iter()
        .map(|m| m.path)
        .collect();
    assert_eq!(paths, vec![".gitignore".to_owned(), "src/lib.rs".to_owned()]);
}
