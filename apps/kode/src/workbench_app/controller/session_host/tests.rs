// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end persistence and recovery tests for `session_host`.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_buffer::ByteOffset;

use super::super::KodeWorkbench;
use super::{default_sessions_dir, workspace_session_paths};
use crate::workbench_app::messages::chrome_layout::W10State;
use crate::workbench_app::shell_state::ShellState;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-feat6-wire-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn default_sessions_dir_is_disabled_under_tests() {
    assert!(default_sessions_dir().is_none());
}

#[test]
fn session_round_trip_restores_tabs_active_cursor_docks_and_split() {
    let ws = Scratch::new("ws");
    let store = Scratch::new("store");
    let _ = fs::write(ws.0.join("alpha.rs"), "line1\nline2\nline3\nline4\n");
    let _ = fs::write(ws.0.join("beta.rs"), "fn beta() {}\n");

    let mut shell = ShellState::default();
    let mut w10 = W10State::default();
    shell.left.open = false;
    shell.right.open = true;
    shell.bottom.open = true;
    w10.layout_prefs.left_dock_width_px = 310.0;
    w10.layout_prefs.right_dock_width_px = 290.0;
    w10.layout_prefs.bottom_drawer_height_px = 240.0;

    let mut wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb
        .open_file_at("alpha.rs", 3, 2)
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("beta.rs").unwrap_or_else(|e| panic!("{e}"));
    if let Some(vid) = wb.active_view_id() {
        shell.w6.tabs_ui.pinned_views.insert(vid.raw());
    }
    wb.split_layout_mut().set_ratio(0.62);
    let _ = wb.open_active_in_secondary_split();
    wb.save_session_to_dir(&store.0, &shell, &w10)
        .unwrap_or_else(|e| panic!("save session failed: {e}"));

    let (snap_path, _) = workspace_session_paths(&store.0, &wb.workspace_root_str());
    assert!(snap_path.is_file());

    // Simulate a clean restart into a fresh skeleton controller.
    let mut wb2 = KodeWorkbench::new_skeleton(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(wb2.restore_session_from_dir(&store.0, &mut shell2, &mut w10_2));

    assert!(!shell2.left.open);
    assert!(shell2.right.open);
    assert!(shell2.bottom.open);
    assert!((w10_2.layout_prefs.left_dock_width_px - 310.0).abs() < 0.5);
    assert!((w10_2.layout_prefs.bottom_drawer_height_px - 240.0).abs() < 0.5);
    assert_eq!(wb2.active_tab().map(|t| t.display_path()), Some("beta.rs"));
    let active_vid = wb2
        .active_view_id()
        .unwrap_or_else(|| panic!("active view missing"));
    assert!(shell2.w6.tabs_ui.is_pinned(active_vid.raw()));
    assert!(wb2.split_layout().split_active);
    assert!((wb2.split_layout().ratio() - 0.62).abs() < 0.01);
}

#[test]
fn hot_exit_draft_restores_dirty_buffer_without_mutating_disk() {
    let ws = Scratch::new("draft-ws");
    let store = Scratch::new("draft-store");
    let file_path = ws.0.join("notes.txt");
    let _ = fs::write(&file_path, "original disk text\n");

    let shell = ShellState::default();
    let w10 = W10State::default();
    let mut wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("notes.txt").unwrap_or_else(|e| panic!("{e}"));
    let len = wb.active_buffer().map_or(0, |b| b.len());
    wb.edit_active(ByteOffset(0), ByteOffset(len), "unsaved hot-exit draft\n")
        .unwrap_or_else(|e| panic!("{e}"));
    wb.save_session_to_dir(&store.0, &shell, &w10)
        .unwrap_or_else(|e| panic!("draft save failed: {e}"));

    // Original file on disk must stay untouched.
    assert_eq!(
        fs::read_to_string(&file_path).unwrap_or_default(),
        "original disk text\n"
    );

    let mut wb2 = KodeWorkbench::new_skeleton(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(wb2.restore_session_from_dir(&store.0, &mut shell2, &mut w10_2));
    assert_eq!(
        wb2.active_tab().map(|t| t.display_path()),
        Some("notes.txt")
    );
    let restored = wb2
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(restored, "unsaved hot-exit draft\n");
    assert!(wb2.active_buffer().is_some_and(|b| b.is_dirty()));
}

#[test]
fn restore_ignores_mismatched_root_and_missing_files() {
    let ws_a = Scratch::new("ws-a");
    let ws_b = Scratch::new("ws-b");
    let store = Scratch::new("mismatch-store");
    let _ = fs::write(ws_a.0.join("gone.rs"), "fn gone() {}\n");
    let _ = fs::write(ws_a.0.join("keep.rs"), "fn keep() {}\n");

    let shell = ShellState::default();
    let w10 = W10State::default();
    let mut wb = KodeWorkbench::new(&ws_a.0).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("gone.rs").unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("keep.rs").unwrap_or_else(|e| panic!("{e}"));
    wb.save_session_to_dir(&store.0, &shell, &w10)
        .unwrap_or_else(|e| panic!("{e}"));

    // Different workspace must not inherit ws_a's snapshot.
    let mut wb_b = KodeWorkbench::new_skeleton(&ws_b.0).unwrap_or_else(|e| panic!("{e}"));
    let mut shell_b = ShellState::default();
    let mut w10_b = W10State::default();
    assert!(!wb_b.restore_session_from_dir(&store.0, &mut shell_b, &mut w10_b));

    // Deleted file is skipped gracefully while keep.rs restores.
    let _ = fs::remove_file(ws_a.0.join("gone.rs"));
    let mut wb_a2 = KodeWorkbench::new_skeleton(&ws_a.0).unwrap_or_else(|e| panic!("{e}"));
    let mut shell_a2 = ShellState::default();
    let mut w10_a2 = W10State::default();
    assert!(wb_a2.restore_session_from_dir(&store.0, &mut shell_a2, &mut w10_a2));
    assert_eq!(
        wb_a2.active_tab().map(|t| t.display_path()),
        Some("keep.rs")
    );
}

#[test]
fn session_restores_bottom_active_panel_and_folded_lines_codec() {
    use crate::workbench_app::shell_state::PanelId;
    use kode_core::session::{
        SessionTabSnapshot, WorkspaceSessionSnapshot, decode_snapshot, encode_snapshot,
    };

    let ws = Scratch::new("bottom-ws");
    let store = Scratch::new("bottom-store");
    let _ = fs::write(
        ws.0.join("a.rs"),
        "fn a() {\n    let x = 1;\n    let y = 2;\n}\n",
    );

    let mut shell = ShellState::default();
    shell.bottom.open = true;
    shell.bottom.active = PanelId::Terminal;
    let w10 = W10State::default();
    let mut wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("a.rs").unwrap_or_else(|e| panic!("{e}"));
    let folded_before = wb.editor.folding_mut().fold(0);
    wb.save_session_to_dir(&store.0, &shell, &w10)
        .unwrap_or_else(|e| panic!("{e}"));

    let mut wb2 = KodeWorkbench::new_skeleton(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(wb2.restore_session_from_dir(&store.0, &mut shell2, &mut w10_2));
    assert_eq!(shell2.bottom.active, PanelId::Terminal);
    assert!(folded_before, "expected line 0 to be foldable in a.rs");
    assert!(wb2.editor.folding().collapsed_anchor_lines().contains(&0));

    let mut snap = WorkspaceSessionSnapshot::new("/repo");
    let mut tab = SessionTabSnapshot::file("src/lib.rs");
    tab.folded_lines = vec![12, 48];
    snap.tabs.push(tab);
    let encoded = encode_snapshot(&snap);
    let decoded = decode_snapshot(&encoded).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(decoded.tabs[0].folded_lines, vec![12, 48]);
}

#[test]
fn discarded_document_draft_is_purged_and_never_recreated() {
    let ws = Scratch::new("discard-ws");
    let store = Scratch::new("discard-store");
    fs::write(ws.0.join("keep.txt"), "base\n").unwrap_or_else(|e| panic!("{e}"));

    let shell = ShellState::default();
    let w10 = W10State::default();
    let mut wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let opened = wb.open_file("keep.txt").unwrap_or_else(|e| panic!("{e}"));
    let doc = opened.document_id();
    let len = wb.active_buffer().map_or(0, |b| b.len());
    wb.edit_active(ByteOffset(0), ByteOffset(len), "dirty\n")
        .unwrap_or_else(|e| panic!("{e}"));
    wb.save_session_to_dir(&store.0, &shell, &w10)
        .unwrap_or_else(|e| panic!("{e}"));
    let (_, drafts) = workspace_session_paths(&store.0, &wb.workspace_root_str());
    assert!(
        !kode_core::session::load_hot_exit_drafts(&drafts)
            .unwrap_or_default()
            .is_empty(),
        "an unsaved document must leave a hot-exit draft"
    );

    // E0-017: discarding the document wipes its draft so reopening cannot resurrect it.
    wb.purge_discarded_recovery(&store.0, &[doc]);
    assert!(
        kode_core::session::load_hot_exit_drafts(&drafts)
            .unwrap_or_default()
            .is_empty()
    );
    // A subsequent session save must not recreate the discarded draft.
    wb.save_session_to_dir(&store.0, &shell, &w10)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        kode_core::session::load_hot_exit_drafts(&drafts)
            .unwrap_or_default()
            .is_empty()
    );
}

#[test]
fn explorer_drag_file_clicks_trigger_session_persist_key_and_restore_both_tabs() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use kpui::prelude::{Tx, ValueState, WindowId};

    use super::super::session_host::persist::{SessionPersistKey, msg_affects_session};
    use crate::workbench_app::messages::explorer_drag::encode_row_click;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};

    let ws = Scratch::new("w13-explorer-tabs");
    let store = Scratch::new("w13-explorer-store");
    let _ = fs::create_dir_all(ws.0.join("src"));
    let _ = fs::write(ws.0.join("src/main.rs"), "fn main() {}\n");
    let _ = fs::write(ws.0.join("src/two_hunks.rs"), "pub fn top() {}\n");

    let controller = KodeWorkbench::new_skeleton(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(controller)),
        WindowId::INVALID,
    ));
    let main_id = state.0.paths.borrow_mut().intern("src/main.rs");
    let hunk_id = state.0.paths.borrow_mut().intern("src/two_hunks.rs");

    // Explorer file clicks dispatch ExplorerDrag, not OpenFile; SessionPersistKey must detect them.
    let click_main = WorkbenchMsg::ExplorerDrag(encode_row_click(main_id, false));
    let click_hunk = WorkbenchMsg::ExplorerDrag(encode_row_click(hunk_id, false));
    assert!(!msg_affects_session(&click_main));

    let k0 = SessionPersistKey::capture(&state.0);
    reduce_workbench(&mut state, click_main, &mut Tx::new())
        .unwrap_or_else(|e| panic!("open main failed: {e:?}"));
    let k1 = SessionPersistKey::capture(&state.0);
    assert_ne!(k0, k1, "opening src/main.rs via ExplorerDrag must change SessionPersistKey");

    reduce_workbench(&mut state, click_hunk, &mut Tx::new())
        .unwrap_or_else(|e| panic!("open two_hunks failed: {e:?}"));
    let k2 = SessionPersistKey::capture(&state.0);
    assert_ne!(k1, k2, "opening src/two_hunks.rs via ExplorerDrag must change SessionPersistKey");

    state
        .0
        .controller
        .borrow()
        .save_session_to_dir(&store.0, &state.0.shell, &state.0.w10)
        .unwrap_or_else(|e| panic!("save failed: {e}"));

    let mut wb2 = KodeWorkbench::new_skeleton(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(wb2.restore_session_from_dir(&store.0, &mut shell2, &mut w10_2));
    let paths: Vec<String> = wb2
        .registry
        .documents()
        .map(|d| d.display_path().to_owned())
        .collect();
    assert!(paths.iter().any(|p| p == "src/main.rs"), "tabs={paths:?}");
    assert!(paths.iter().any(|p| p == "src/two_hunks.rs"), "tabs={paths:?}");
    assert_eq!(
        wb2.active_tab().map(|t| t.display_path()),
        Some("src/two_hunks.rs")
    );

    // Quick Open, Tab Context Menu, and FocusSplitGroup must stay flagged as session-affecting.
    assert!(msg_affects_session(&WorkbenchMsg::QuickOpenAcceptRow(0)));
    assert!(msg_affects_session(&WorkbenchMsg::TabContextAction(0)));
    assert!(msg_affects_session(&WorkbenchMsg::FocusSplitGroup(0)));
}
