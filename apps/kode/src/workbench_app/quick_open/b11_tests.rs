// @author kongweiguang
#![deny(unsafe_code)]

//! B11 regression tests for recent-file ping-pong and `file:line:col` acceptance.

use std::sync::Arc;

use kode_core::WorkspaceFileIndex;

use super::{QuickOpenAccept, QuickOpenMode, QuickOpenState};

#[test]
fn recent_files_mode_preselects_previous_file_for_ping_pong() {
    let index = Arc::new(WorkspaceFileIndex::from_paths(
        vec!["a.rs".to_owned(), "b.rs".to_owned(), "c.rs".to_owned()],
        1,
    ));
    let mut state = QuickOpenState::new();
    state.set_workspace_gen(1);
    assert!(state.apply_index_snapshot(index));
    state.mru.record_file("a.rs");
    state.mru.record_file("b.rs");

    state.open_with_mode(QuickOpenMode::RecentFiles);
    assert_eq!(state.mode(), QuickOpenMode::Files);
    assert_eq!(state.selected, 1, "Ctrl+E must preselect the previous file");
    assert_eq!(state.items[0].title, "b.rs");
    assert_eq!(state.items[1].title, "a.rs");
    assert_eq!(
        state.accept_selected(),
        Some(QuickOpenAccept::OpenFile {
            path: "a.rs".to_owned()
        })
    );
}

#[test]
fn file_query_with_line_col_opens_exact_location() {
    let index = Arc::new(WorkspaceFileIndex::from_paths(
        vec!["src/main.rs".to_owned()],
        1,
    ));
    let mut state = QuickOpenState::new();
    state.set_workspace_gen(1);
    assert!(state.apply_index_snapshot(index));
    state.open_with_mode(QuickOpenMode::Files);
    state.set_query("src/main.rs:42:7".to_owned());
    assert_eq!(
        state.accept_selected(),
        Some(QuickOpenAccept::OpenFileAt {
            path: "src/main.rs".to_owned(),
            line: 42,
            col: 7,
        })
    );
}
