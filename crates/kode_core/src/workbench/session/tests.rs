// @author kongweiguang
#![deny(unsafe_code)]

//! Session persistence and recovery behavior conformance tests.

use super::*;

/// Confirms tabs, split geometry, and dirty recovery revisions survive a JSONC round-trip.
#[test]
fn session_snapshot_round_trips_through_jsonc_text() {
    let recovery = match RecoveryEntry::new("doc-1", "src/雪.rs", 100, 102, RecoveryReason::Crash)
    {
        Ok(entry) => entry,
        Err(error) => panic!("unexpected recovery error: {error}"),
    };
    let split = match SessionSplit::new("terminal", 0.35) {
        Ok(split) => split,
        Err(error) => panic!("unexpected split error: {error}"),
    };
    let snapshot = match SessionSnapshot::new(
        vec!["src/main.rs".to_owned(), "src/雪.rs".to_owned()],
        Some("explorer".to_owned()),
        vec![split],
        vec![recovery],
    ) {
        Ok(snapshot) => snapshot,
        Err(error) => panic!("unexpected session error: {error}"),
    };
    let serialized = match snapshot.to_jsonc() {
        Ok(serialized) => serialized,
        Err(error) => panic!("unexpected serialization error: {error}"),
    };
    assert_eq!(SessionSnapshot::from_jsonc(&serialized), Ok(snapshot));
}

/// Confirms malformed recovery data cannot replace a previously committed session.
#[test]
fn malformed_recovery_data_is_rejected_without_store_mutation() {
    let store = SessionStore::default();
    let before = store.snapshot();
    let result = store.load_text(
        r#"{"version":1,"openTabs":[],"activePanel":null,"splitLayout":[],"dirtyRecovery":[{"documentId":"d","path":"x","savedRevision":8,"currentRevision":2,"reason":"crash"}]}"#,
    );
    assert_eq!(result, Err(SessionError::InvalidRecoveryEntry));
    assert_eq!(store.snapshot(), before);
}

/// Confirms recovery UX distinguishes external file changes from crash snapshots.
#[test]
fn recovery_manager_builds_explicit_prompts() {
    let entry = match RecoveryEntry::new("doc", "file.rs", 1, 2, RecoveryReason::ExternalChange) {
        Ok(entry) => entry,
        Err(error) => panic!("unexpected recovery error: {error}"),
    };
    let snapshot = match SessionSnapshot::new(vec![], None, vec![], vec![entry]) {
        Ok(snapshot) => snapshot,
        Err(error) => panic!("unexpected session error: {error}"),
    };
    let prompts = RecoveryManager.prompts(&snapshot);
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].reason(), RecoveryReason::ExternalChange);
}
