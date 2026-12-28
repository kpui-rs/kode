// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for Find & Replace revision fencing, selection prefill, Find-in-Selection,
//! and invalid-regex safety (`WP-P7-3A-FIND-FOLD-OUTLINE`).

use super::*;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::i18n::tr;
use kpui::prelude::WindowId;
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn replace_all_rejects_stale_revision_after_document_edit() {
    let root = std::env::temp_dir().join(format!("kode_w7b_find_stale_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let file = root.join("sample.txt");
    std::fs::write(&file, "foo bar foo").unwrap_or_else(|e| panic!("write: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    controller
        .open_file("sample.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);

    let mut find = FindReplaceState {
        open: true,
        replace_open: true,
        query: "foo".to_string(),
        replacement: "baz".to_string(),
        ..FindReplaceState::default()
    };
    assert!(run_find_with_state(
        &mut state,
        &mut find,
        SearchDirection::Forward
    ));
    assert!(find.match_revision.is_some());

    // Edit document after find so the stored revision becomes stale.
    state
        .controller
        .borrow_mut()
        .insert_text_at_cursor("!")
        .unwrap_or_else(|e| panic!("edit: {e}"));
    assert!(replace_all_with_state(&mut state, &mut find));
    assert_eq!(
        find.error.as_deref(),
        Some(tr("search-doc-changed").as_str())
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn find_prefill_in_selection_and_invalid_regex_behave_safely() {
    let root = std::env::temp_dir().join(format!("kode_p73a_find_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(root.join("doc.txt"), "alpha beta\ngamma alpha\ndelta\n")
        .unwrap_or_else(|e| panic!("write: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    controller
        .open_file("doc.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);

    // Single-line selection prefills query; multi-line selection arms Find-in-Selection.
    let mut find = FindReplaceState::default();
    find.open_find();
    find.prefill_from_selection("alpha", (0, 5));
    assert_eq!(find.query, "alpha");
    assert!(!find.in_selection);

    find.prefill_from_selection("alpha beta\ngamma", (0, 16));
    assert!(find.in_selection);
    assert_eq!(find.selection_scope, Some((0, 16)));
    state.controller.borrow_mut().place_cursor_at_byte(0, false);
    assert!(run_find_with_state(
        &mut state,
        &mut find,
        SearchDirection::Forward
    ));
    assert_eq!(find.error, None);
    // Scoped to `(0, 16)`, only line 1's match falls inside the selection.
    assert_eq!(find.match_lines, vec![1]);

    // Turning Find-in-Selection off widens scrollbar ticks to both match lines.
    find.toggle_in_selection(None);
    assert!(run_find_with_state(
        &mut state,
        &mut find,
        SearchDirection::Forward
    ));
    assert_eq!(find.match_lines, vec![1, 2]);

    // Invalid regex reports an error without panicking or leaving stale match revision.
    find.toggle_regex();
    find.query = "[unclosed".to_string();
    assert!(run_find_with_state(
        &mut state,
        &mut find,
        SearchDirection::Forward
    ));
    assert!(find.error.is_some());
    assert!(find.match_status.is_none());
    assert!(find.match_revision.is_none());
    assert!(find.match_lines.is_empty());

    find.close();
    assert!(!find.in_selection);
    assert!(find.match_lines.is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn find_toggle_in_selection_command_round_trips() {
    use crate::workbench_app::messages::{Command, WorkbenchMsg};
    let raw = Command::FindToggleInSelection.raw();
    assert_eq!(raw, 228);
    assert!(matches!(
        Command::decode(raw),
        WorkbenchMsg::FindToggleInSelection
    ));
    let focus_raw = Command::FindFocusQuery.raw();
    assert_eq!(focus_raw, 229);
    assert!(matches!(
        Command::decode(focus_raw),
        WorkbenchMsg::FindFocusQuery
    ));
}

#[test]
fn find_focus_query_command_focuses_find_input() {
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::messages::WorkbenchMsg;
    let root = std::env::temp_dir().join(format!("kode_p77d_focus_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.w6.find_replace.open_replace();
    state.shell.w6.find_replace.focus_replace = true;
    state.shell.active_input = ActiveInput::Editor;
    crate::workbench_app::messages::reduce_tools::reduce_find_replace(
        &mut state,
        WorkbenchMsg::FindFocusQuery,
    );
    assert_eq!(state.shell.active_input, ActiveInput::EditorFind);
    assert!(!state.shell.w6.find_replace.focus_replace);
    let _ = std::fs::remove_dir_all(&root);
}
