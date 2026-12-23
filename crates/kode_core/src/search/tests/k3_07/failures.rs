// @author kongweiguang

//! Binary, encoding, unreadable-file, regex, and large-file cases.

use std::fs;
use std::sync::Arc;

use crate::search::{GlobalSearchEngine, SearchError, SearchQuery};
use crate::workspace::StdWorkspaceFs;

use super::common::{FixtureFs, TempWorkspace, run_query};

/// Verifies graceful binary, invalid UTF-8, permission, and regex-pattern failures.
#[test]
fn binary_unreadable_and_invalid_regex_failures_are_reported_without_panics() {
    let source = Arc::new(FixtureFs::from_files([
        ("binary.bin", b"needle\0needle".to_vec()),
        ("invalid.txt", vec![0xff, 0xfe]),
        ("blocked.rs", b"needle".to_vec()),
        ("ok.rs", b"needle".to_vec()),
    ]));
    source.mark_unreadable("blocked.rs");
    let (completion, hits) = run_query(
        Arc::clone(&source),
        SearchQuery::new("needle").with_case_sensitive(true),
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(completion.files_skipped_binary, 1);
    assert_eq!(completion.files_skipped_invalid_utf8, 1);
    assert_eq!(completion.files_unreadable, 1);
    let engine = GlobalSearchEngine::new(source, 1);
    let error = engine.start_search(SearchQuery::new("(").with_regex(true));
    assert!(matches!(error, Err(SearchError::InvalidPattern { .. })));
}

/// Confirms the production disk reader finds content after the former 2 MiB cutoff.
#[test]
fn large_disk_file_above_two_mib_is_searched_without_a_default_cutoff() {
    let root = TempWorkspace::new("large");
    let mut content = vec![b'a'; 2 * 1024 * 1024 + 17];
    content.extend_from_slice(b"large_file_marker\n");
    fs::write(root.path().join("large.rs"), content)
        .unwrap_or_else(|error| panic!("large file write failed: {error}"));
    let (completion, hits) = run_query(
        Arc::new(StdWorkspaceFs::new(root.path())),
        SearchQuery::new("large_file_marker").with_case_sensitive(true),
    );
    assert!(completion.complete);
    assert!(!completion.truncated);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 1);
    assert_eq!(hits[0].column, (2 * 1024 * 1024 + 18) as u64);
}
