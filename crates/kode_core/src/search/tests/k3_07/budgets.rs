// @author kongweiguang

//! Exact global retained-hit and payload budget checks.

use std::fs;
use std::mem::size_of;
use std::sync::Arc;

use crate::search::{
    GlobalSearchEngine, MAX_RETAINED_SEARCH_BYTES, MAX_RETAINED_SEARCH_HITS, SearchQuery,
    SearchTruncationReason,
};

use crate::workspace::StdWorkspaceFs;

use super::common::{FixtureFs, TempWorkspace};

/// Verifies both exact production ceilings and configured hard retention stops.
#[test]
fn retained_hit_and_payload_budgets_are_hard_and_explicit() {
    assert_eq!(MAX_RETAINED_SEARCH_HITS, 100_000);
    assert_eq!(MAX_RETAINED_SEARCH_BYTES, 16_777_216);
    let source = Arc::new(FixtureFs::from_files([(
        "file.rs",
        b"needle needle needle needle\n".to_vec(),
    )]));
    let hit_limited = GlobalSearchEngine::with_retention_budget(
        Arc::clone(&source),
        1,
        2,
        MAX_RETAINED_SEARCH_BYTES,
    );
    let subscription = hit_limited
        .start_search(SearchQuery::new("needle").with_case_sensitive(true))
        .unwrap_or_else(|error| panic!("hit-limited query did not start: {error}"));
    let batches = super::common::collect_until_complete(&subscription);
    let completion = batches
        .iter()
        .find(|batch| batch.complete)
        .unwrap_or_else(|| panic!("hit-limit completion missing"));
    assert_eq!(completion.hit_count, 2);
    assert!(completion.retained_bytes <= MAX_RETAINED_SEARCH_BYTES);
    assert!(completion.truncated);
    assert_eq!(
        completion.truncation_reason,
        Some(SearchTruncationReason::HitLimit)
    );

    let byte_budget = size_of::<crate::search::SearchHit>() + "file.rs".len() + "needle".len();
    let byte_limited = GlobalSearchEngine::with_retention_budget(source, 1, 100, byte_budget);
    let subscription = byte_limited
        .start_search(SearchQuery::new("needle").with_case_sensitive(true))
        .unwrap_or_else(|error| panic!("byte-limited query did not start: {error}"));
    let batches = super::common::collect_until_complete(&subscription);
    let completion = batches
        .iter()
        .find(|batch| batch.complete)
        .unwrap_or_else(|| panic!("byte-limit completion missing"));
    assert_eq!(completion.hit_count, 1);
    assert_eq!(completion.retained_bytes, byte_budget);
    assert_eq!(
        completion.truncation_reason,
        Some(SearchTruncationReason::ByteLimit)
    );
}

/// Exercises the production 16 MiB payload ceiling with full-size retained match strings.
#[test]
fn production_search_stops_at_sixteen_mib_payload_limit() {
    let root = TempWorkspace::new("payload-cap");
    let needle = vec![b'n'; 4_096];
    let mut content = Vec::with_capacity((needle.len() + 1) * 4_300);
    for _ in 0..4_300 {
        content.extend_from_slice(&needle);
        content.push(b'\n');
    }
    fs::write(root.path().join("payload.rs"), content)
        .unwrap_or_else(|error| panic!("payload fixture write failed: {error}"));
    let pattern = String::from_utf8(needle)
        .unwrap_or_else(|error| panic!("ASCII fixture pattern was invalid: {error}"));
    let engine = GlobalSearchEngine::new(Arc::new(StdWorkspaceFs::new(root.path())), 1);
    let subscription = engine
        .start_search(SearchQuery::new(pattern).with_case_sensitive(true))
        .unwrap_or_else(|error| panic!("payload-cap query did not start: {error}"));
    let batches = super::common::collect_until_complete(&subscription);
    let completion = batches
        .iter()
        .find(|batch| batch.complete)
        .unwrap_or_else(|| panic!("payload-cap completion missing"));
    let per_hit_bytes = size_of::<crate::search::SearchHit>() + "payload.rs".len() + 4_096;
    let expected_hits = MAX_RETAINED_SEARCH_BYTES / per_hit_bytes;
    assert_eq!(completion.hit_count, expected_hits);
    assert_eq!(completion.retained_bytes, expected_hits * per_hit_bytes);
    assert!(completion.retained_bytes <= 16_777_216);
    assert!(completion.truncated);
    assert_eq!(
        completion.truncation_reason,
        Some(SearchTruncationReason::ByteLimit)
    );
}

/// Exercises the production 100,000-hit ceiling on a compact repeated-match file.
#[test]
fn production_search_stops_at_exactly_one_hundred_thousand_hits() {
    let body = "x\n".repeat(MAX_RETAINED_SEARCH_HITS + 1);
    let source = Arc::new(FixtureFs::from_files([("many.txt", body.into_bytes())]));
    let engine = GlobalSearchEngine::new(source, 1);
    let subscription = engine
        .start_search(SearchQuery::new("x").with_case_sensitive(true))
        .unwrap_or_else(|error| panic!("production-budget query did not start: {error}"));
    let batches = super::common::collect_until_complete(&subscription);
    let completion = batches
        .iter()
        .find(|batch| batch.complete)
        .unwrap_or_else(|| panic!("production hit-limit completion missing"));
    assert_eq!(completion.hit_count, 100_000);
    assert!(completion.retained_bytes <= MAX_RETAINED_SEARCH_BYTES);
    assert!(completion.truncated);
    assert_eq!(
        completion.truncation_reason,
        Some(SearchTruncationReason::HitLimit)
    );
}
