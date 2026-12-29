// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for path normalization, `MultiWorkspaceRegistry`, session codec,
//! atomic persistence, and crash-safe hot-exit draft recovery.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    DockLayoutSnapshot, HotExitDraft, MultiWorkspaceRegistry, SESSION_SCHEMA_VERSION,
    SessionCodecError, SessionTabSnapshot, SplitLayoutSnapshot, WorkspaceSessionSnapshot,
    decode_snapshot, encode_snapshot, load_hot_exit_drafts, load_snapshot,
    normalize_workspace_path, remove_hot_exit_draft, save_snapshot_atomic,
    write_hot_exit_draft_atomic,
};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode_wp_feat6_{tag}_{}_{nanos}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn normalize_workspace_path_dedups_windows_variants_and_keeps_roots() {
    assert_eq!(normalize_workspace_path(r"\\?\C:\kong\repo\"), "c:/kong/repo");
    assert_eq!(
        normalize_workspace_path(r"\\?\UNC\srv\share\repo\"),
        "//srv/share/repo"
    );
    assert_eq!(normalize_workspace_path("C:/kong/repo///"), "c:/kong/repo");
    assert_eq!(normalize_workspace_path(r"C:\"), "c:/");
    assert_eq!(normalize_workspace_path("/"), "/");
    assert_eq!(normalize_workspace_path("   "), "");
}

#[test]
fn multi_workspace_registry_dedups_switches_reorders_and_closes_safely() {
    let mut reg = MultiWorkspaceRegistry::new();
    assert_eq!(reg.open_workspace(r"C:\proj\alpha"), Some(0));
    assert_eq!(reg.open_workspace(r"\\?\c:/proj/alpha/"), Some(0));
    assert_eq!(reg.open_paths().len(), 1);

    assert_eq!(reg.open_workspace("/proj/beta"), Some(1));
    assert_eq!(reg.open_workspace("/proj/gamma"), Some(2));
    assert_eq!(reg.recent_paths()[0], "/proj/gamma");
    assert_eq!(reg.switch_next(), Some("c:/proj/alpha"));
    assert_eq!(reg.switch_prev(), Some("/proj/gamma"));
    assert!(reg.move_active_up());
    assert_eq!(reg.active_index(), Some(1));
    assert_eq!(reg.open_paths()[1], "/proj/gamma");
    assert!(reg.move_active_down());
    assert_eq!(reg.active_index(), Some(2));

    assert!(reg.close_workspace("/proj/gamma"));
    assert_eq!(reg.active_path(), Some("/proj/beta"));
    assert!(reg.close_workspace("/proj/beta"));
    assert!(reg.close_workspace("c:/proj/alpha"));
    assert_eq!(reg.active_index(), None);
}

#[test]
fn snapshot_codec_round_trips_and_rejects_bad_versions_or_bounds() {
    let mut snap = WorkspaceSessionSnapshot::new(r"C:\work\kode");
    let mut main_tab = SessionTabSnapshot::file("src/main.rs");
    main_tab.cursor_line = 42;
    main_tab.cursor_col = 9;
    main_tab.scroll_top_px = 512.5;
    main_tab.pinned = true;
    snap.tabs.push(main_tab);
    snap.tabs.push(SessionTabSnapshot::untitled("Untitled-1"));
    snap.active_tab = Some(0);
    snap.split = Some(SplitLayoutSnapshot {
        split_ratio: 0.6,
        vertical: true,
        secondary_tab_index: Some(1),
    });
    snap.docks = DockLayoutSnapshot {
        left_open: true,
        left_width_px: 280.0,
        right_open: true,
        right_width_px: 240.0,
        bottom_open: true,
        bottom_height_px: 190.0,
    };

    let encoded = encode_snapshot(&snap);
    let decoded = decode_snapshot(&encoded).unwrap_or_else(|e| panic!("decode failed: {e}"));
    assert_eq!(decoded.version, SESSION_SCHEMA_VERSION);
    assert_eq!(decoded.root_path, "c:/work/kode");
    assert_eq!(decoded.tabs, snap.tabs);
    assert_eq!(decoded.active_tab, Some(0));
    assert_eq!(decoded.split, snap.split);
    assert_eq!(decoded.docks, snap.docks);

    assert!(matches!(
        decode_snapshot(r#"{"version": 99, "root": "c:/a"}"#),
        Err(SessionCodecError::UnsupportedVersion(99))
    ));
    assert!(matches!(
        decode_snapshot(r#"{"version": 1, "root": "c:/a", "split": {"ratio": 0.99}}"#),
        Err(SessionCodecError::Invalid(_))
    ));
    assert!(matches!(
        decode_snapshot(r#"{"version": 1, "root": "c:/a", "activeTab": 3, "tabs": []}"#),
        Err(SessionCodecError::Invalid(_))
    ));
}

#[test]
fn atomic_snapshot_and_hot_exit_draft_round_trip_and_reject_traversal() {
    let dir = TempDirGuard::new("atomic");
    let snap_path = dir.0.join("session.json");
    let mut snap = WorkspaceSessionSnapshot::new(dir.0.display().to_string());
    snap.tabs.push(SessionTabSnapshot::file("README.md"));
    snap.active_tab = Some(0);
    save_snapshot_atomic(&snap_path, &snap).unwrap_or_else(|e| panic!("save failed: {e}"));
    let loaded = load_snapshot(&snap_path).unwrap_or_else(|e| panic!("load failed: {e}"));
    assert_eq!(loaded.tabs.len(), 1);
    assert_eq!(loaded.tabs[0].path, "README.md");

    let drafts_dir = dir.0.join("drafts");
    let draft = HotExitDraft {
        draft_id: "draft-01".to_owned(),
        target_path: Some("src/lib.rs".to_owned()),
        title: "lib.rs".to_owned(),
        content: "fn main() {\n\tprintln!(\"hi\");\n}\n".to_owned(),
        saved_revision: 1,
        current_revision: 4,
    };
    write_hot_exit_draft_atomic(&drafts_dir, &draft)
        .unwrap_or_else(|e| panic!("draft write failed: {e}"));
    let restored = load_hot_exit_drafts(&drafts_dir)
        .unwrap_or_else(|e| panic!("draft load failed: {e}"));
    assert_eq!(restored, vec![draft]);

    let bad = HotExitDraft {
        draft_id: "../escape".to_owned(),
        target_path: None,
        title: "bad".to_owned(),
        content: "nope".to_owned(),
        saved_revision: 0,
        current_revision: 1,
    };
    assert!(matches!(
        write_hot_exit_draft_atomic(&drafts_dir, &bad),
        Err(SessionCodecError::Invalid(_))
    ));
    remove_hot_exit_draft(&drafts_dir, "draft-01")
        .unwrap_or_else(|e| panic!("draft remove failed: {e}"));
    let empty = load_hot_exit_drafts(&drafts_dir)
        .unwrap_or_else(|e| panic!("draft reload failed: {e}"));
    assert!(empty.is_empty());
}
