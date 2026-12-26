// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for `NavHistory`, `BookmarkStore`, `related`, `links`, and `WorkspaceSessionSnapshot`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::bookmarks::{BOOKMARK_GUTTER_ICON_PX, BookmarkStore};
use super::history::{MAX_NAV_HISTORY_ENTRIES, NavEntry, NavHistory, NavReason, extract_three_line_snippet};
use super::links::{ClickableLink, detect_links_in_line, link_at_byte};
use super::related::find_related_file;
use super::session::{
    DockLayoutSnapshot, EditorSplitSnapshot, SESSION_SAVE_INTERVAL_MS, SESSION_SCHEMA_VERSION,
    TabSessionState, WorkspaceSessionSnapshot, deserialize_session, load_session_checked,
    probe_restorable_tabs, save_session_atomic,
};

#[test]
fn nav_history_dedups_within_two_lines_and_caps_at_128() {
    let mut hist = NavHistory::new();
    let snippet = extract_three_line_snippet(&["a", "b", "c", "d"], 2);
    assert_eq!(snippet, vec!["a", "b", "c"]);

    hist.push(NavEntry::new("src/main.rs", 10, 1, NavReason::Edit).with_snippet(snippet));
    // Within +/-2 lines in same file coalesces instead of pushing a duplicate frame.
    hist.push(NavEntry::new("src/main.rs", 12, 4, NavReason::Definition));
    assert_eq!(hist.back_len(), 1);
    assert_eq!(hist.recent_locations().len(), 1);
    assert_eq!(hist.recent_locations()[0].line, 12);

    // Jump farther away creates a new frame.
    hist.push(NavEntry::new("src/main.rs", 25, 1, NavReason::Symbol));
    hist.push(NavEntry::new("src/diag.rs", 7, 1, NavReason::Diagnostic));
    hist.push(NavEntry::new("src/bm.rs", 9, 1, NavReason::Bookmark));
    assert!(hist.can_go_back());
    assert_eq!(hist.back_len(), 4);

    for i in 0..(MAX_NAV_HISTORY_ENTRIES + 25) {
        hist.push(NavEntry::new("src/lib.rs", (i as u64) * 10 + 1, 1, NavReason::Search));
    }
    assert_eq!(hist.back_len(), MAX_NAV_HISTORY_ENTRIES);
    assert_eq!(hist.recent_locations().len(), MAX_NAV_HISTORY_ENTRIES);

    let back = hist.go_back(Some(NavEntry::new("src/end.rs", 1, 1, NavReason::Edit)));
    assert!(back.is_some());
    assert!(hist.can_go_forward());
    let fwd = hist.go_forward(back);
    assert_eq!(fwd.map(|e| e.path), Some(PathBuf::from("src/end.rs")));

    assert!(hist.last_edit_location().is_none());
    hist.record_edit(NavEntry::new("src/edited.rs", 42, 7, NavReason::Edit));
    assert_eq!(
        hist.last_edit_location().map(|e| (e.path.as_path(), e.line, e.col)),
        Some((Path::new("src/edited.rs"), 42, 7))
    );
}

#[test]
fn bookmark_store_handles_mnemonics_wraparound_and_grouping() {
    let mut store = BookmarkStore::new();
    assert!(store.toggle("b.rs", 20, "fn beta"));
    assert!(store.toggle("a.rs", 5, "fn alpha"));
    assert!(store.toggle_mnemonic("b.rs", 40, '1', "entry"));
    assert!(store.has_bookmark("a.rs", 5));
    assert_eq!(store.find_by_mnemonic('1').map(|b| b.line), Some(40));

    // Reassigning mnemonic '1' clears it from the previous line.
    assert!(store.toggle_mnemonic("a.rs", 5, '1', "new entry"));
    assert_eq!(store.find_by_mnemonic('1').map(|b| b.path.as_str()), Some("a.rs"));
    assert!(store.has_bookmark("b.rs", 40));

    assert_eq!(store.next_after("b.rs", 40).map(|b| b.path.as_str()), Some("a.rs"));
    assert_eq!(store.prev_before("a.rs", 5).map(|b| b.line), Some(40));
    assert_eq!(store.grouped_by_file().len(), 2);
    assert_eq!(BOOKMARK_GUTTER_ICON_PX, 10.0);
    let rebuilt = BookmarkStore::from_entries(store.entries().to_vec());
    assert_eq!(rebuilt, store);
}

#[test]
fn related_file_resolver_switches_headers_and_rust_tests() {
    let existing: BTreeSet<PathBuf> = [
        PathBuf::from("src/widget.cpp"),
        PathBuf::from("include/widget.h"),
        PathBuf::from("src/parser.rs"),
        PathBuf::from("tests/parser.rs"),
    ]
    .into_iter()
    .collect();
    let exists = |p: &Path| existing.contains(p);

    assert_eq!(
        find_related_file(Path::new("include/widget.h"), exists),
        Some(PathBuf::from("src/widget.cpp"))
    );
    assert_eq!(
        find_related_file(Path::new("src/widget.cpp"), exists),
        Some(PathBuf::from("include/widget.h"))
    );
    assert_eq!(
        find_related_file(Path::new("src/parser.rs"), exists),
        Some(PathBuf::from("tests/parser.rs"))
    );
    assert_eq!(
        find_related_file(Path::new("tests/parser.rs"), exists),
        Some(PathBuf::from("src/parser.rs"))
    );
}

#[test]
fn link_detector_parses_urls_and_file_line_col_references() {
    let line = "see (https://example.com/docs), src/main.rs:42:7 and C:\\repo\\lib.rs:12.";
    let links = detect_links_in_line(line);
    assert_eq!(links.len(), 3);
    assert_eq!(
        links[0].1,
        ClickableLink::Url("https://example.com/docs".to_owned())
    );
    assert_eq!(
        links[1].1,
        ClickableLink::FileLocation {
            path: "src/main.rs".to_owned(),
            line: 42,
            col: 7,
        }
    );
    assert_eq!(
        links[2].1,
        ClickableLink::FileLocation {
            path: "C:\\repo\\lib.rs".to_owned(),
            line: 12,
            col: 1,
        }
    );
    let hit = line.find("src/main.rs").unwrap_or(0);
    assert_eq!(link_at_byte(line, hit), Some(links[1].1.clone()));
}

#[test]
fn nav_history_and_session_restore_roundtrip() {
    let mut bookmarks = BookmarkStore::new();
    bookmarks.toggle_mnemonic("src/app.rs", 18, 'a', "main");

    let snapshot = WorkspaceSessionSnapshot {
        schema_version: SESSION_SCHEMA_VERSION,
        open_tabs: vec![
            TabSessionState {
                path: "src/app.rs".to_owned(),
                cursor_line: 18,
                cursor_col: 5,
                selection: Some((100, 120)),
                scroll_line: 12,
                folds: vec![4, 22],
                preview_mode: Some("split".to_owned()),
            },
            TabSessionState {
                path: "missing/deleted.rs".to_owned(),
                cursor_line: 1,
                cursor_col: 1,
                selection: None,
                scroll_line: 0,
                folds: Vec::new(),
                preview_mode: None,
            },
        ],
        split_tree: Some(EditorSplitSnapshot {
            orientation: "horizontal".to_owned(),
            ratio: 0.5,
            secondary_tabs: vec!["src/lib.rs".to_owned()],
            secondary_active: Some("src/lib.rs".to_owned()),
        }),
        active_tab_path: Some("src/app.rs".to_owned()),
        dock_layout: DockLayoutSnapshot {
            left_open: true,
            left_width: 268.0,
            right_open: true,
            right_width: 288.0,
            bottom_open: false,
            bottom_height: 240.0,
            outline_in_project_bottom: true,
            outline_bottom_height: 180.0,
        },
        bookmarks: bookmarks.entries().to_vec(),
    };

    assert_eq!(SESSION_SAVE_INTERVAL_MS, 30_000);
    let dir = std::env::temp_dir().join(format!("kode-f6-session-{}", std::process::id()));
    let path = dir.join(".kode").join("session.json");
    save_session_atomic(&path, &snapshot).unwrap_or_else(|e| panic!("save failed: {e}"));
    let restored = load_session_checked(&path);
    assert_eq!(restored, snapshot);

    // Corrupt or legacy schema_version degrades gracefully to empty v2 snapshot.
    assert!(deserialize_session("{not-json").is_none());
    assert!(deserialize_session("{\"schema_version\":1,\"open_tabs\":[]}").is_none());
    std::fs::write(&path, "corrupt").unwrap_or_else(|e| panic!("write corrupt failed: {e}"));
    assert_eq!(load_session_checked(&path), WorkspaceSessionSnapshot::default());

    // Missing paths are greyed out non-blockingly with close allowed.
    let probed = probe_restorable_tabs(&snapshot.open_tabs, |p| p == Path::new("src/app.rs"), 500);
    assert!(probed[0].available && !probed[0].greyed_out);
    assert!(!probed[1].available && probed[1].greyed_out && probed[1].can_close);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ctrl_click_link_opens_file_location_and_returns_false_on_plain_code() {
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::navigation::links::try_open_ctrl_click_link;
    use kpui::prelude::WindowId;

    let dir = std::env::temp_dir().join(format!(
        "kode-p77a-ctrl-link-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("src"));
    let _ = std::fs::write(dir.join("src/target.rs"), "fn a() {}\nfn b() {}\nfn target() {}\n");
    let _ = std::fs::write(
        dir.join("src/main.rs"),
        "// see src/target.rs:3:4\nlet plain = 42;\n",
    );
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("init failed: {e}")),
    ));
    controller
        .borrow_mut()
        .open_file("src/main.rs")
        .unwrap_or_else(|e| panic!("open main failed: {e}"));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);

    // Clicking plain identifier returns false so Alt/Ctrl+Click multi-cursor stays intact.
    let plain_offset = state
        .controller
        .borrow()
        .line_byte_range_for_view(2)
        .map_or(0, |(s, _)| s + 4);
    assert!(!try_open_ctrl_click_link(&mut state, 2, plain_offset));

    // Clicking `src/target.rs:3:4` returns true and navigates to src/target.rs:3:4.
    let link_offset = state
        .controller
        .borrow()
        .line_byte_range_for_view(1)
        .map_or(0, |(s, _)| s + 10);
    assert!(try_open_ctrl_click_link(&mut state, 1, link_offset));
    let nav = state.controller.borrow().active_nav_location();
    assert_eq!(nav, Some(("src/target.rs".to_owned(), 3, 4)));
    let _ = std::fs::remove_dir_all(&dir);
}
