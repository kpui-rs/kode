// @author kongweiguang
#![deny(unsafe_code)]

//! A3 session restore tests for pending fold application on shortened or missing files.

use std::fs;
use std::time::Duration;

use super::a3_tests::{
    TempWorkspace, active_text, assert_lsp_consistent, fold_anchors, outline_names, wait_idle,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::chrome_layout::W10State;
use crate::workbench_app::shell_state::ShellState;

#[test]
fn session_fold_restore_applies_valid_lines_once_and_discards_shortened_lines() {
    let ws = TempWorkspace::new("session-short-ws");
    let store = TempWorkspace::new("session-short-store");
    ws.write(
        "a.rs",
        "fn a() {\n    let x = 1;\n}\nfn b() {\n    let y = 2;\n}\n",
    );
    let shell = ShellState::default();
    let w10 = W10State::default();
    let mut wb = ws.open_workbench();
    wb.open_file("a.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    wb.set_fold_anchor_collapsed(0, true);
    wb.set_fold_anchor_collapsed(3, true);
    assert_eq!(fold_anchors(&wb), vec![0, 3]);
    wb.save_session_to_dir(&store.path, &shell, &w10)
        .unwrap_or_else(|error| panic!("save session failed: {error}"));

    let short = "fn a() {\n    let x = 1;\n}\n";
    fs::write(ws.path.join("a.rs"), short)
        .unwrap_or_else(|error| panic!("shorten failed: {error}"));
    let mut restored = KodeWorkbench::new_skeleton(&ws.path)
        .unwrap_or_else(|error| panic!("restore init failed: {error}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(restored.restore_session_from_dir(&store.path, &mut shell2, &mut w10_2));
    wait_idle(&mut restored, Duration::from_secs(5));
    assert_eq!(active_text(&restored), short);
    assert_eq!(outline_names(&restored), vec!["a".to_owned()]);
    assert_eq!(
        fold_anchors(&restored),
        vec![0],
        "out-of-range folded line must be discarded while valid line applies"
    );
    for _ in 0..5 {
        let _ = restored.poll_deferred_analysis(std::time::Instant::now());
        assert!(!restored.editor_composition().has_pending_analysis());
        assert_eq!(fold_anchors(&restored), vec![0]);
    }
    assert_lsp_consistent(&restored);
}

#[test]
fn session_fold_restore_skips_missing_file_without_retry() {
    let ws = TempWorkspace::new("session-missing-ws");
    let store = TempWorkspace::new("session-missing-store");
    ws.write("keep.rs", "fn keep() {\n    let k = 1;\n}\n");
    ws.write("gone.rs", "fn gone() {\n    let g = 2;\n}\n");
    let shell = ShellState::default();
    let w10 = W10State::default();
    let mut wb = ws.open_workbench();
    wb.open_file("keep.rs")
        .unwrap_or_else(|error| panic!("open keep failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    wb.open_file("gone.rs")
        .unwrap_or_else(|error| panic!("open gone failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    wb.set_fold_anchor_collapsed(0, true);
    wb.save_session_to_dir(&store.path, &shell, &w10)
        .unwrap_or_else(|error| panic!("save session failed: {error}"));
    fs::remove_file(ws.path.join("gone.rs"))
        .unwrap_or_else(|error| panic!("delete gone failed: {error}"));

    let mut restored = KodeWorkbench::new_skeleton(&ws.path)
        .unwrap_or_else(|error| panic!("restore init failed: {error}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(restored.restore_session_from_dir(&store.path, &mut shell2, &mut w10_2));
    wait_idle(&mut restored, Duration::from_secs(5));
    assert_eq!(
        restored.active_tab().map(|tab| tab.display_path()),
        Some("keep.rs")
    );
    assert_eq!(outline_names(&restored), vec!["keep".to_owned()]);
    for _ in 0..5 {
        let _ = restored.poll_deferred_analysis(std::time::Instant::now());
        assert!(!restored.editor_composition().has_pending_analysis());
    }
    assert!(restored.oldest_service_error().is_none());
    assert_lsp_consistent(&restored);
}
