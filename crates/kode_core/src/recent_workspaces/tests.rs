// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for [`RecentWorkspaces`] deduplication, pruning, JSON codec, and atomic writes.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    MAX_RECENT_WORKSPACES, RecentWorkspaces, RecentWorkspacesError, canonical_key_with_case,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kode_core_recent_ws_{label}_{}_{seq}",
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
fn record_open_dedupes_promotes_and_enforces_cap() {
    let mut recent = RecentWorkspaces::new();
    for i in 0..15_u64 {
        recent.record_open(format!("C:\\work\\repo_{i}\\"), 100 + i);
    }
    assert_eq!(recent.len(), MAX_RECENT_WORKSPACES);
    assert_eq!(recent.entries()[0].display_name, "repo_14");
    assert_eq!(recent.entries()[0].path, "C:/work/repo_14");
    assert_eq!(
        recent.entries()[MAX_RECENT_WORKSPACES - 1].display_name,
        "repo_3"
    );

    // Re-opening repo_5 promotes it to index 0 without increasing len.
    recent.record_open("C:/work/repo_5", 999);
    assert_eq!(recent.len(), MAX_RECENT_WORKSPACES);
    assert_eq!(recent.entries()[0].display_name, "repo_5");
    assert_eq!(recent.entries()[0].last_opened_epoch_secs, 999);

    assert!(recent.remove("C:\\work\\repo_5\\"));
    assert!(!recent.remove("C:/work/does_not_exist"));
    assert_eq!(recent.len(), MAX_RECENT_WORKSPACES - 1);
}

#[test]
fn record_open_strips_windows_verbatim_prefixes() {
    let mut recent = RecentWorkspaces::new();
    recent.record_open(r"\\?\C:\work\verbatim_repo\", 1001);
    assert_eq!(recent.entries()[0].path, "C:/work/verbatim_repo");
    recent.record_open(r"\\?\UNC\srv\share\unc_repo", 1002);
    assert_eq!(recent.entries()[0].path, "//srv/share/unc_repo");
    assert!(recent.remove(r"\\?\UNC\srv\share\unc_repo"));
    assert!(recent.remove(r"\\?\C:\work\verbatim_repo"));
    assert!(recent.is_empty());
}

#[test]
fn canonical_key_folds_case_when_requested() {
    assert_eq!(
        canonical_key_with_case("C:/Work/MyApp", true),
        canonical_key_with_case("c:/work/myapp", true)
    );
    assert_ne!(
        canonical_key_with_case("/Work/MyApp", false),
        canonical_key_with_case("/work/myapp", false)
    );
}

#[cfg(windows)]
#[test]
fn record_open_dedupes_case_insensitively_on_windows() {
    let mut recent = RecentWorkspaces::new();
    recent.record_open("C:\\Projects\\Kode", 10);
    recent.record_open("c:/projects/kode/", 20);
    assert_eq!(recent.len(), 1);
    assert_eq!(recent.entries()[0].last_opened_epoch_secs, 20);
    assert_eq!(recent.entries()[0].display_name, "kode");
}

#[test]
fn prune_missing_returns_removed_stale_paths_explicitly() {
    let dir = TempDir::new("prune");
    let live = dir.path.join("live_project");
    let stale = dir.path.join("deleted_project");
    fs::create_dir_all(&live).unwrap();

    let mut recent = RecentWorkspaces::new();
    recent.record_open(live.to_string_lossy().into_owned(), 10);
    recent.record_open(stale.to_string_lossy().into_owned(), 20);

    let removed = recent.prune_missing();
    assert_eq!(removed.len(), 1);
    assert!(removed[0].ends_with("deleted_project"));
    assert_eq!(recent.len(), 1);
    assert_eq!(recent.entries()[0].display_name, "live_project");
}

#[test]
fn json_round_trip_preserves_escaped_and_unicode_entries() {
    let mut recent = RecentWorkspaces::new();
    recent.record_open("C:/work/项目 \"alpha\"\t1", 123_456);
    recent.record_open("C:/work/beta", 789);

    let encoded = recent.to_json();
    let decoded = RecentWorkspaces::from_json(&encoded).unwrap();
    assert_eq!(decoded, recent);
}

#[test]
fn from_json_rejects_corrupt_and_invalid_schema_inputs() {
    let invalid_cases = [
        "",
        "{not json",
        "[]",
        r#"{"version":2,"entries":[]}"#,
        r#"{"version":"1","entries":[]}"#,
        r#"{"version":1,"entries":[],"extra":true}"#,
        r#"{"version":1}"#,
        r#"{"version":1,"entries":[{"path":"","displayName":"x","lastOpenedEpochSecs":1}]}"#,
        r#"{"version":1,"entries":[{"path":"a/b","displayName":"b","lastOpenedEpochSecs":-1}]}"#,
        r#"{"version":1,"entries":[{"path":"a/b","displayName":"b","lastOpenedEpochSecs":1,"bad":2}]}"#,
    ];
    for input in invalid_cases {
        let result = RecentWorkspaces::from_json(input);
        assert!(result.is_err(), "expected rejection for input: {input}");
    }

    assert!(matches!(
        RecentWorkspaces::from_json(r#"{"version":9,"entries":[]}"#),
        Err(RecentWorkspacesError::UnsupportedVersion(9))
    ));
}

#[test]
fn save_and_load_atomic_round_trip_replaces_existing_file() {
    let dir = TempDir::new("atomic");
    let target = dir.path.join("state/recent.json");

    let mut first = RecentWorkspaces::new();
    first.record_open("C:/work/first", 10);
    first.save_to_path(&target).unwrap();
    assert_eq!(RecentWorkspaces::load_from_path(&target).unwrap(), first);

    let mut second = first;
    second.record_open("C:/work/second", 20);
    second.save_to_path(&target).unwrap();
    assert_eq!(RecentWorkspaces::load_from_path(&target).unwrap(), second);

    // Ensure no temp artifact remains beside the target file.
    let sibling_names: Vec<String> = fs::read_dir(target.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(sibling_names, vec!["recent.json".to_owned()]);
}

#[test]
fn pin_toggle_sorts_pinned_first_survives_reopen_and_loads_legacy_json() {
    let mut recent = RecentWorkspaces::new();
    recent.record_open("C:/work/first", 10);
    recent.record_open("C:/work/second", 20);
    recent.record_open("C:/work/third", 30);

    assert!(recent.toggle_pin("C:/work/first"));
    assert_eq!(recent.entries()[0].display_name, "first");
    assert!(recent.entries()[0].pinned);

    // Re-opening a pinned entry preserves its pin and keeps it at the top.
    recent.record_open("C:/work/first", 40);
    assert!(recent.entries()[0].pinned);

    // Filling past MAX_RECENT_WORKSPACES never evicts the pinned entry.
    for i in 0..15_u64 {
        recent.record_open(format!("C:/work/extra_{i}"), 100 + i);
    }
    assert_eq!(recent.len(), MAX_RECENT_WORKSPACES);
    assert!(recent.entries().iter().any(|e| e.display_name == "first" && e.pinned));

    // Legacy payloads without `pinned` decode cleanly with `pinned == false`.
    let legacy = r#"{"version":1,"entries":[{"path":"C:/work/old","displayName":"old","lastOpenedEpochSecs":7}]}"#;
    let decoded = RecentWorkspaces::from_json(legacy).unwrap();
    assert!(!decoded.entries()[0].pinned);
}
