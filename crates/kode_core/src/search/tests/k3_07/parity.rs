// @author kongweiguang

//! Shared-kernel parity and production ignore-walk coverage.

use std::fs;
use std::sync::Arc;

use crate::search::SearchQuery;
use crate::workspace::StdWorkspaceFs;

use super::common::{FixtureFs, TempWorkspace, kernel_locations, run_query};

/// Verifies literal, Unicode case-insensitive literal, and regex parity against Ctrl+F.
#[test]
fn global_search_matches_shared_buffer_kernel_locations() {
    let text = "Alpha aa aab Straße STRASSE βeta\nA a|b\n".to_owned();
    let source = Arc::new(FixtureFs::from_files([(
        "sample.txt",
        text.as_bytes().to_vec(),
    )]));
    let queries = [
        SearchQuery::new("Alpha").with_case_sensitive(true),
        SearchQuery::new("straße"),
        SearchQuery::new("a*")
            .with_case_sensitive(true)
            .with_regex(true),
        SearchQuery::new("a+")
            .with_case_sensitive(true)
            .with_regex(true),
        SearchQuery::new("a|b")
            .with_case_sensitive(true)
            .with_regex(true),
    ];
    for query in queries {
        let expected = kernel_locations(&query, &text);
        let (_, hits) = run_query(Arc::clone(&source), query);
        let actual = hits
            .into_iter()
            .map(|hit| (hit.line, hit.column, hit.matched_text))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }
}

/// Exercises production `ignore::WalkBuilder` with nested rules and a negated filename rule.
#[test]
fn streams_nested_gitignore_walk_with_negated_rules() {
    let root = TempWorkspace::new("ignore");
    fs::create_dir_all(root.path().join("src"))
        .unwrap_or_else(|error| panic!("nested directory creation failed: {error}"));
    fs::write(root.path().join(".gitignore"), "*.tmp\n")
        .unwrap_or_else(|error| panic!("root ignore write failed: {error}"));
    fs::write(root.path().join("src/.gitignore"), "skip.rs\n!keep.rs\n")
        .unwrap_or_else(|error| panic!("nested ignore write failed: {error}"));
    fs::write(root.path().join("src/skip.rs"), "needle\n")
        .unwrap_or_else(|error| panic!("ignored file write failed: {error}"));
    fs::write(root.path().join("src/keep.rs"), "needle\n")
        .unwrap_or_else(|error| panic!("negated file write failed: {error}"));
    fs::write(root.path().join("hidden.tmp"), "needle\n")
        .unwrap_or_else(|error| panic!("ignored tmp write failed: {error}"));
    fs::write(root.path().join("main.rs"), "needle\n")
        .unwrap_or_else(|error| panic!("root file write failed: {error}"));
    let (completion, hits) = run_query(
        Arc::new(StdWorkspaceFs::new(root.path())),
        SearchQuery::new("needle").with_case_sensitive(true),
    );
    let paths = hits.into_iter().map(|hit| hit.path).collect::<Vec<_>>();
    assert!(completion.complete);
    assert!(paths.iter().any(|path| path == "main.rs"));
    assert!(paths.iter().any(|path| path == "src/keep.rs"));
    assert!(
        !paths.iter().any(|path| path == "src/skip.rs"),
        "ignored path was returned: {paths:?}"
    );
    assert!(!paths.iter().any(|path| path == "hidden.tmp"));
}

/// Builds a disk monorepo fixture with a non-git root, sub-repo `.gitignore`, and ignored trees.
fn create_monorepo_fixture(ws: &std::path::Path) {
    fs::write(ws.join(".gitignore"), "/code/.wt-*/\n")
        .unwrap_or_else(|e| panic!("root .gitignore: {e}"));
    for dir in [
        "code/kode/.git/objects/ab",
        "code/kode/target/debug",
        "code/kode/src",
        "code/kode/docs",
        "code/.wt-parallel/src",
        "code/kpui/.git",
        "code/kpui/src",
        "code/kpui/node_modules/pkg",
        "code/kpui/target/debug",
    ] {
        fs::create_dir_all(ws.join(dir)).unwrap_or_else(|e| panic!("mkdir {dir}: {e}"));
    }
    fs::write(ws.join("code/kode/.gitignore"), "/target/\n")
        .unwrap_or_else(|e| panic!("kode .gitignore: {e}"));
    for file in [
        "code/kode/src/main.rs",
        "code/kode/docs/target_notes.rs",
        "code/kode/target/debug/build.rs",
        "code/kode/.git/objects/ab/meta",
        "code/.wt-parallel/src/wt.rs",
        "code/kpui/src/lib.rs",
        "code/kpui/node_modules/pkg/index.js",
        "code/kpui/target/debug/gen.rs",
    ] {
        fs::write(ws.join(file), "monorepo_needle\n")
            .unwrap_or_else(|e| panic!("write {file}: {e}"));
    }
}

/// Builds an equivalent in-memory directory tree fixture for the `walk_source` path.
fn create_monorepo_memory_fs() -> FixtureFs {
    let mem = FixtureFs::default();
    let mut tree_dirs: std::collections::HashMap<String, Vec<crate::workspace::FsEntry>> =
        std::collections::HashMap::new();
    let mut tree_files = std::collections::HashMap::new();
    for (rel, bytes) in [
        (".gitignore", b"/code/.wt-*/\n".to_vec()),
        ("code/kode/.gitignore", b"/target/\n".to_vec()),
        ("code/kode/src/main.rs", b"monorepo_needle\n".to_vec()),
        (
            "code/kode/docs/target_notes.rs",
            b"monorepo_needle\n".to_vec(),
        ),
        (
            "code/kode/target/debug/build.rs",
            b"monorepo_needle\n".to_vec(),
        ),
        ("code/.wt-parallel/src/wt.rs", b"monorepo_needle\n".to_vec()),
        ("code/kpui/src/lib.rs", b"monorepo_needle\n".to_vec()),
        (
            "code/kpui/node_modules/pkg/index.js",
            b"monorepo_needle\n".to_vec(),
        ),
    ] {
        let parts: Vec<&str> = rel.split('/').collect();
        for depth in 0..parts.len().saturating_sub(1) {
            let parent = parts[..depth].join("/");
            let dir_name = parts[depth];
            let list = tree_dirs.entry(parent).or_default();
            if !list.iter().any(|entry| entry.name() == dir_name) {
                list.push(crate::workspace::FsEntry::new(dir_name, true, 0));
            }
        }
        let parent = parts[..parts.len().saturating_sub(1)].join("/");
        let file_name = parts[parts.len().saturating_sub(1)];
        tree_dirs
            .entry(parent)
            .or_default()
            .push(crate::workspace::FsEntry::new(
                file_name,
                false,
                bytes.len() as u64,
            ));
        tree_files.insert(rel.to_owned(), bytes);
    }
    if let Ok(mut dirs) = mem.dirs.lock() {
        *dirs = tree_dirs;
    }
    if let Ok(mut files) = mem.files.lock() {
        *files = tree_files;
    }
    mem
}

/// Verifies monorepo root and nested sub-repo `.gitignore` rules, plus `Ign` opt-in.
#[test]
fn monorepo_nested_gitignore_skips_target_node_modules_and_worktrees() {
    let root = TempWorkspace::new("monorepo_ignore");
    let ws = root.path();
    create_monorepo_fixture(ws);
    let expected_default = vec![
        "code/kode/docs/target_notes.rs",
        "code/kode/src/main.rs",
        "code/kpui/src/lib.rs",
    ];

    // Default search (`include_ignored == false` -> `respect_gitignore == true`).
    let (done_default, hits_default) = run_query(
        Arc::new(StdWorkspaceFs::new(ws)),
        SearchQuery::new("monorepo_needle").with_respect_gitignore(true),
    );
    assert!(done_default.complete);
    let mut default_paths: Vec<String> = hits_default.into_iter().map(|h| h.path).collect();
    default_paths.sort();
    assert_eq!(default_paths, expected_default);

    // Explicit `Ign` toggle (`include_ignored == true` -> `respect_gitignore == false`).
    let (done_all, hits_all) = run_query(
        Arc::new(StdWorkspaceFs::new(ws)),
        SearchQuery::new("monorepo_needle").with_respect_gitignore(false),
    );
    assert!(done_all.complete);
    let all_paths: Vec<String> = hits_all.into_iter().map(|h| h.path).collect();
    for expected in [
        "code/kode/target/debug/build.rs",
        "code/.wt-parallel/src/wt.rs",
        "code/kpui/node_modules/pkg/index.js",
        "code/kpui/target/debug/gen.rs",
    ] {
        assert!(all_paths.iter().any(|p| p == expected), "missing {expected} in {all_paths:?}");
    }
    assert!(
        !all_paths.iter().any(|p| p.contains("/.git/")),
        "Git metadata must stay excluded even with include_ignored=true: {all_paths:?}"
    );

    // Same root `/code/.wt-*/` and nested `/target/` rules on the in-memory `walk_source` path.
    let (_, mem_hits) = run_query(
        Arc::new(create_monorepo_memory_fs()),
        SearchQuery::new("monorepo_needle").with_respect_gitignore(true),
    );
    let mut mem_paths: Vec<String> = mem_hits.into_iter().map(|h| h.path).collect();
    mem_paths.sort();
    assert_eq!(mem_paths, expected_default);
}
