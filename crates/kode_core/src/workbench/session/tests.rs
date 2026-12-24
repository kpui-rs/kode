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

/// Confirms the complete legacy mapping, deduplication, and unavailable-panel retention.
#[test]
fn v1_migration_maps_aliases_deduplicates_and_preserves_plugin_slots() {
    let legacy = r#"{
        "version": 1,
        "openTabs": ["src/main.rs"],
        "activePanel": "explorer",
        "splitLayout": [
            {"panelId":"explorer","ratio":0.1,"scopeId":99},
            {"panelId":"project","ratio":0.4},
            {"panelId":"extensions","ratio":0.2},
            {"panelId":"source-control","ratio":0.2},
            {"panelId":"run","ratio":0.2},
            {"panelId":"editor","ratio":0.2},
            {"panelId":"plugin:missing","ratio":0.2},
            {"panelId":"temporarily-unavailable","ratio":0.2}
        ],
        "dirtyRecovery": []
    }"#;
    let migrated = match migrate::migrate_v1_to_v2(legacy) {
        Ok(snapshot) => snapshot,
        Err(error) => panic!("v1 migration failed: {error}"),
    };
    assert_eq!(migrated.active_panel(), Some("project"));
    assert_eq!(migrated.open_tabs(), &[String::from("src/main.rs")]);
    let ids = migrated
        .split_layout()
        .iter()
        .map(|split| split.panel_id())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![
            "project",
            "plugins",
            "commit",
            "placeholder:run",
            "plugin:missing",
            "temporarily-unavailable",
        ]
    );
    assert_eq!(migrated.split_layout()[0].ratio(), 0.4);
    assert!(migrated.split_layout()[3].is_placeholder_panel());
    assert!(migrated.split_layout()[5].is_placeholder_panel());
    let serialized = match migrated.to_jsonc() {
        Ok(serialized) => serialized,
        Err(error) => panic!("v2 serialization failed: {error}"),
    };
    assert!(serialized.contains("\"version\":2"));
    assert!(!serialized.contains("scopeId"));
    assert!(!serialized.contains("\"editor\""));
    assert_eq!(SessionSnapshot::from_jsonc(&serialized), Ok(migrated));
}

/// Confirms explicit v2 entries win regardless of whether they appear before or after aliases.
#[test]
fn v1_migration_prefers_explicit_v2_duplicate_in_either_order() {
    for splits in [
        r#"[{"panelId":"explorer","ratio":0.1},{"panelId":"project","ratio":0.8}]"#,
        r#"[{"panelId":"project","ratio":0.8},{"panelId":"explorer","ratio":0.1}]"#,
    ] {
        let source = format!(
            "{{\"version\":1,\"openTabs\":[],\"activePanel\":null,\"splitLayout\":{splits},\"dirtyRecovery\":[]}}"
        );
        let migrated = match migrate::migrate_v1_to_v2(&source) {
            Ok(snapshot) => snapshot,
            Err(error) => panic!("duplicate migration failed: {error}"),
        };
        assert_eq!(migrated.split_layout().len(), 1);
        assert_eq!(migrated.split_layout()[0].panel_id(), "project");
        assert_eq!(migrated.split_layout()[0].ratio(), 0.8);
    }
}

/// Confirms editor classification and all unchanged v2 panel IDs.
#[test]
fn migration_classifies_editor_and_preserves_stable_ids() {
    assert!(migrate::classify_panel_migration("editor").is_editor_topology());
    for panel in [
        "project",
        "search",
        "commit",
        "outline",
        "git",
        "terminal",
        "problems",
        "output",
        "plugins",
        "notifications",
        "preview",
    ] {
        assert_eq!(migrate::migrate_panel_id(panel), panel);
    }
    assert_eq!(migrate::migrate_panel_id("explorer"), "project");
    assert_eq!(migrate::migrate_panel_id("extensions"), "plugins");
    assert_eq!(migrate::migrate_panel_id("source-control"), "commit");
    assert_eq!(migrate::migrate_panel_id("run"), "placeholder:run");
}

/// Confirms runtime scope values are rejected rather than persisted as panel identities.
#[test]
fn migration_rejects_runtime_scope_panel_values() {
    let source = r#"{"version":1,"openTabs":[],"activePanel":null,"splitLayout":[{"panelId":"ScopeId(42)","ratio":0.5}],"dirtyRecovery":[]}"#;
    assert_eq!(
        migrate::migrate_v1_to_v2(source),
        Err(SessionError::InvalidIdentity)
    );
}
