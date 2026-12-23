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
