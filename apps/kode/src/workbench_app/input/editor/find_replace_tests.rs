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

#[test]
fn find_alt_enter_selects_all_matches_as_multicursors_and_focuses_editor() {
    let root = std::env::temp_dir().join(format!("kode_w37_alt_enter_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(root.join("multi.rs"), "let foo = 1;\nlet foobar = foo;\nlet z = foo;\n")
        .unwrap_or_else(|e| panic!("write: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    controller
        .open_file("multi.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    state.shell.active_input = ActiveInput::EditorFind;

    let mut find = FindReplaceState::default();
    find.open_find();
    find.query = "foo".to_string();
    find.whole_word = true;

    // Alt+Enter selects only whole-word `foo` occurrences (3 hits, skipping `foobar`).
    assert!(handle_find_replace_key(&mut state, &mut find, VK_RETURN, MOD_ALT));
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert_eq!(state.shell.w6.multi_cursor_count, 3);
    assert_eq!(state.shell.w6.editor_extra_selections.len(), 2);
    assert_eq!(find.match_status.as_deref(), Some("1/3"));

    // Typing immediately replaces all 3 selected occurrences simultaneously.
    let opts = state.controller.borrow().multicursor_edit_options(4, false);
    let proj = state
        .controller
        .borrow_mut()
        .apply_multicursor_command_tuple(
            &kode_editor::multicursor::MultiCursorCommand::InsertText("bar".to_string()),
            &opts,
            true,
        )
        .unwrap_or_else(|e| panic!("mc edit: {e}"));
    assert_eq!(proj.0, 3);
    let text = state
        .controller
        .borrow()
        .active_tab()
        .and_then(|t| t.buffer().read_text().ok())
        .unwrap_or_default();
    assert_eq!(text, "let bar = 1;\nlet foobar = bar;\nlet z = bar;\n");

    // Zero matches keeps focus in EditorFind and displays the localized No results label.
    state.shell.active_input = ActiveInput::EditorFind;
    find.query = "absent_symbol_xyz".to_string();
    assert!(handle_find_replace_key(&mut state, &mut find, VK_RETURN, MOD_ALT));
    assert_eq!(state.shell.active_input, ActiveInput::EditorFind);
    assert_eq!(find.match_status.as_deref(), Some(no_results_label().as_str()));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn find_next_and_prev_wrap_and_center_offscreen_matches_without_jumping_visible() {
    let root = std::env::temp_dir().join(format!("kode_w37_find_center_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let mut body = String::new();
    for line in 1..=120 {
        if line == 3 || line == 90 {
            body.push_str("needle_hit here\n");
        } else {
            body.push_str("plain filler line\n");
        }
    }
    std::fs::write(root.join("scroll.txt"), body).unwrap_or_else(|e| panic!("write: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    controller
        .open_file("scroll.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    controller.set_viewport_metrics(20, 80);
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);

    let mut find = FindReplaceState::default();
    find.open_find();
    find.query = "needle_hit".to_string();

    // First Enter lands on line 3 (already visible in [0, 20)), keeping scroll_line at 0.
    assert!(handle_find_replace_key(&mut state, &mut find, VK_RETURN, 0));
    assert_eq!(find.match_status.as_deref(), Some("1/2"));
    assert_eq!(state.shell.editor_scroll_line, 0);

    // Second Enter jumps to offscreen line 90 (0-based 89) and centers around 89 - 10 = 79.
    assert!(handle_find_replace_key(&mut state, &mut find, VK_RETURN, 0));
    assert_eq!(find.match_status.as_deref(), Some("2/2"));
    assert_eq!(state.shell.editor_scroll_line, 79);

    // Third Enter wraps back to line 3 (0-based 2), centering clamps cleanly to 0.
    assert!(handle_find_replace_key(&mut state, &mut find, VK_RETURN, 0));
    assert_eq!(find.match_status.as_deref(), Some("1/2"));
    assert_eq!(state.shell.editor_scroll_line, 0);

    // Shift+Enter wraps backwards to line 90 and centers around 79 again.
    assert!(handle_find_replace_key(&mut state, &mut find, VK_RETURN, MOD_SHIFT));
    assert_eq!(find.match_status.as_deref(), Some("2/2"));
    assert_eq!(state.shell.editor_scroll_line, 79);

    // F3 / Shift+F3 behave identically.
    assert!(handle_find_replace_key(&mut state, &mut find, VK_F3, 0));
    assert_eq!(find.match_status.as_deref(), Some("1/2"));
    assert!(handle_find_replace_key(&mut state, &mut find, VK_F3, MOD_SHIFT));
    assert_eq!(find.match_status.as_deref(), Some("2/2"));
    assert_eq!(state.shell.editor_scroll_line, 79);

    // Zero-match query sets the localized No results label.
    find.query = "no_such_token".to_string();
    assert!(handle_find_replace_key(&mut state, &mut find, VK_RETURN, 0));
    assert_eq!(find.match_status.as_deref(), Some(no_results_label().as_str()));

    let _ = std::fs::remove_dir_all(&root);
}

fn open_find_test_state(tag: &str, content: &str) -> (std::path::PathBuf, WorkbenchState) {
    let root = std::env::temp_dir().join(format!("kode_w49_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(root.join("sample.rs"), content).unwrap_or_else(|e| panic!("write: {e}"));
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    controller
        .open_file("sample.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    (root, state)
}

fn active_buffer_text(state: &WorkbenchState) -> String {
    state
        .controller
        .borrow()
        .active_tab()
        .and_then(|t| t.buffer().read_text().ok())
        .unwrap_or_default()
}

#[test]
fn regex_replace_expands_captures_literals_and_undoes_in_one_step() {
    let src = "fn billing_run() {}\nfn invoice_emit() {}\n";
    let (root, mut state) = open_find_test_state("regex_cap", src);
    let mut find = FindReplaceState {
        open: true,
        replace_open: true,
        query: r"fn (\w+)".to_string(),
        replacement: "pub def $1 /* $$ $9 */".to_string(),
        regex: true,
        ..FindReplaceState::default()
    };
    assert!(run_find_with_state(&mut state, &mut find, SearchDirection::Forward));
    assert_eq!(find.match_status.as_deref(), Some("1/2"));
    assert!(replace_current_with_state(&mut state, &mut find));
    assert_eq!(
        active_buffer_text(&state),
        "pub def billing_run /* $  */() {}\nfn invoice_emit() {}\n"
    );
    assert!(replace_all_with_state(&mut state, &mut find));
    assert_eq!(
        active_buffer_text(&state),
        "pub def billing_run /* $  */() {}\npub def invoice_emit /* $  */() {}\n"
    );
    // Reset to original and verify Replace All executes as ONE single undo step.
    let (root2, mut state2) = open_find_test_state("regex_undo", "fn a_b() {}\nfn c_d() {}\n");
    let mut find2 = FindReplaceState {
        open: true,
        replace_open: true,
        query: r"(\w+)_(\w+)".to_string(),
        replacement: "$2_$1".to_string(),
        regex: true,
        ..FindReplaceState::default()
    };
    assert!(run_find_with_state(&mut state2, &mut find2, SearchDirection::Forward));
    assert!(replace_all_with_state(&mut state2, &mut find2));
    assert_eq!(active_buffer_text(&state2), "fn b_a() {}\nfn d_c() {}\n");
    assert_eq!(state2.controller.borrow_mut().undo_active(), Ok(true));
    assert_eq!(active_buffer_text(&state2), "fn a_b() {}\nfn c_d() {}\n");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&root2);
}

#[test]
fn preserve_case_adapts_upper_title_and_lower_tokens_and_command_round_trips() {
    use crate::workbench_app::messages::{Command, WorkbenchMsg};
    let (root, mut state) = open_find_test_state("preserve_case", "FOO Foo foo\n");
    let mut find = FindReplaceState {
        open: true,
        replace_open: true,
        query: "foo".to_string(),
        replacement: "bar".to_string(),
        preserve_case: true,
        ..FindReplaceState::default()
    };
    assert!(run_find_with_state(&mut state, &mut find, SearchDirection::Forward));
    assert_eq!(find.match_status.as_deref(), Some("1/3"));
    assert!(replace_all_with_state(&mut state, &mut find));
    assert_eq!(active_buffer_text(&state), "BAR Bar bar\n");
    assert_eq!(state.controller.borrow_mut().undo_active(), Ok(true));
    assert_eq!(active_buffer_text(&state), "FOO Foo foo\n");

    assert_eq!(Command::FindTogglePreserveCase.raw(), 258);
    assert!(matches!(Command::decode(258), WorkbenchMsg::SearchSetScope(100)));
    assert_eq!(Command::FindFocusReplace.raw(), 259);
    assert!(matches!(Command::decode(259), WorkbenchMsg::SearchSetScope(101)));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn in_selection_scopes_counter_wrap_replace_and_updates_end_offset() {
    let src = "foo\nfoo foo\nfoo\n";
    let (root, mut state) = open_find_test_state("in_sel", src);
    // Select strictly line 2 ("foo foo\n" = bytes 4..12).
    let mut find = FindReplaceState {
        open: true,
        replace_open: true,
        query: "foo".to_string(),
        replacement: "quxbaz".to_string(),
        in_selection: true,
        selection_scope: Some((4, 12)),
        ..FindReplaceState::default()
    };
    assert!(run_find_with_state(&mut state, &mut find, SearchDirection::Forward));
    assert_eq!(find.match_status.as_deref(), Some("1/2"));
    assert!(run_find_with_state(&mut state, &mut find, SearchDirection::Forward));
    assert_eq!(find.match_status.as_deref(), Some("2/2"));
    assert!(run_find_with_state(&mut state, &mut find, SearchDirection::Forward));
    assert_eq!(find.match_status.as_deref(), Some("1/2"));

    // Replace one shifts selection end from 12 -> 15 (+3 bytes).
    assert!(replace_current_with_state(&mut state, &mut find));
    assert_eq!(find.selection_scope, Some((4, 15)));
    assert_eq!(active_buffer_text(&state), "foo\nquxbaz foo\nfoo\n");

    // Replace All replaces only the remaining match inside (4, 15) -> (4, 18).
    assert!(replace_all_with_state(&mut state, &mut find));
    assert_eq!(find.selection_scope, Some((4, 18)));
    assert_eq!(active_buffer_text(&state), "foo\nquxbaz quxbaz\nfoo\n");
    let _ = std::fs::remove_dir_all(&root);
}
