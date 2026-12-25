// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for search hit grouping and comma-separated glob filtering.

use std::borrow::Cow;

use crate::search::SearchHit;

use super::{
    GlobFilter, SearchGroupSummary, filter_hits_by_glob, group_search_hits, summarize_search_groups,
};

fn hit(path: &str, line: u64, column: u64, text: &str) -> SearchHit {
    SearchHit {
        path: path.to_owned(),
        line,
        column,
        matched_text: text.to_owned(),
        snippet: std::sync::Arc::from(text),
        snippet_match_bytes: 0..text.len(),
    }
}

#[test]
fn group_search_hits_preserves_first_seen_order_and_normalizes_paths() {
    let hits = vec![
        hit("src/b.rs", 10, 1, "alpha"),
        hit("src\\a.rs", 3, 2, "beta"),
        hit("./src/b.rs", 25, 4, "gamma"),
        hit("src/a.rs", 9, 5, "delta"),
    ];

    let groups = group_search_hits(&hits);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].path, Cow::Borrowed("src/b.rs"));
    assert_eq!(groups[0].hit_count(), 2);
    assert_eq!(groups[0].hits[0].line, 10);
    assert_eq!(groups[0].hits[1].line, 25);

    assert_eq!(groups[1].path, Cow::Borrowed("src/a.rs"));
    assert_eq!(groups[1].hit_count(), 2);
    assert_eq!(groups[1].hits[0].line, 3);
    assert_eq!(groups[1].hits[1].line, 9);

    let summaries = summarize_search_groups(&hits);
    assert_eq!(
        summaries,
        vec![
            SearchGroupSummary {
                path: "src/b.rs".to_owned(),
                hit_count: 2,
                first_line: Some(10),
            },
            SearchGroupSummary {
                path: "src/a.rs".to_owned(),
                hit_count: 2,
                first_line: Some(3),
            },
        ]
    );
}

#[test]
fn glob_filter_handles_includes_excludes_directories_and_empty_spec() {
    let empty = GlobFilter::parse(" ,  , !  ");
    assert!(empty.is_empty());
    assert!(empty.matches("anything/at/all.bin"));

    let filter = GlobFilter::parse("*.rs, *.toml, !target/, !*.lock");
    assert!(filter.matches("src/main.rs"));
    assert!(filter.matches("crates\\kode_core\\Cargo.toml"));
    assert!(!filter.matches("target/debug/main.rs"));
    assert!(!filter.matches("crates/x/target/gen.rs"));
    assert!(!filter.matches("Cargo.lock"));
    assert!(!filter.matches("README.md"));

    let exclude_only = GlobFilter::parse("!node_modules/, !src/gen/");
    assert!(exclude_only.matches("src/main.rs"));
    assert!(!exclude_only.matches("node_modules/pkg/index.js"));
    assert!(!exclude_only.matches("src/gen/bindings.rs"));
    assert!(exclude_only.matches("other/src/gen/keep.rs"));
}

#[test]
fn glob_filter_handles_nested_slash_patterns_and_hit_filtering() {
    let filter = GlobFilter::parse("src/**/*.rs, !src/tests/*");
    assert!(filter.matches("src/lib.rs"));
    assert!(filter.matches("src/a/b/mod_free.rs"));
    assert!(!filter.matches("src/tests/smoke.rs"));
    assert!(!filter.matches("apps/main.rs"));

    let hits = vec![
        hit("src/lib.rs", 1, 1, "fn"),
        hit("src/tests/smoke.rs", 2, 1, "fn"),
        hit("apps/main.rs", 3, 1, "fn"),
        hit("src/core/engine.rs", 4, 1, "fn"),
    ];
    let kept = filter_hits_by_glob(&hits, &filter);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].path, "src/lib.rs");
    assert_eq!(kept[1].path, "src/core/engine.rs");
}
