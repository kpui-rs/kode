// @author kongweiguang
#![deny(unsafe_code)]

//! E3 end-to-end IME session, dedup, key-ownership, and terminal preedit integration tests.
//!
//! These exercise the live routing paths rather than hand-built state so the guarantees match the
//! user's real entry points: a commit lands once, repeated real characters both insert, a target
//! switch cancels the stale session, and terminal preedit never reaches the PTY before commit.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::ime;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

fn temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode-e3-ime-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn window() -> WindowId {
    let generation = std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
    WindowId::new(1, generation)
}

fn buffer_text(state: &WorkbenchState) -> String {
    state
        .controller
        .borrow()
        .active_tab()
        .and_then(|tab| tab.buffer().read_text().ok())
        .unwrap_or_default()
}

fn buffer_revision(state: &WorkbenchState) -> u64 {
    state
        .controller
        .borrow()
        .active_tab()
        .map_or(0, |tab| tab.buffer().revision().raw())
}

fn commit_text(state: &mut WorkbenchState, text: &str) -> bool {
    let event = PlatformEvent::TextInput {
        window: state.window_id,
        text: text.to_string(),
        from_ime: true,
    };
    crate::workbench_app::input::routing::handle_platform_input(state, &event)
}

#[test]
fn composition_owns_navigation_keys_and_cancel_restores_shortcuts() {
    let dir = temp_dir("keys");
    let _ = fs::write(dir.join("a.txt"), "abc\n");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("a.txt").unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), window());
    state.shell.focus_editor();
    ime::clear_session_for_test();
    ime::apply_ime_text(&mut state, None, "ni");
    for (virtual_key, modifiers) in [
        (0x1Bu32, 0u16),
        (0x0D, 0),
        (0x08, 0),
        (0x25, 0),
        (0x27, 0),
        (0x26, 0),
        (0x28, 0),
        (0x5A, 2),
    ] {
        assert!(
            ime::ime_should_consume_key(&state, virtual_key, modifiers),
            "key {virtual_key:#x} must belong to the IME while composing"
        );
    }
    ime::clear_ime_state(&mut state, None);
    for (virtual_key, modifiers) in [(0x1Bu32, 0u16), (0x5A, 2)] {
        assert!(
            !ime::ime_should_consume_key(&state, virtual_key, modifiers),
            "key {virtual_key:#x} must resume after cancel"
        );
    }
    ime::clear_session_for_test();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ime_session_records_target_revision_range_and_cancels_on_switch() {
    let dir = temp_dir("session");
    let _ = fs::write(dir.join("a.txt"), "hello\n");
    let _ = fs::write(dir.join("b.txt"), "world\n");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("a.txt").unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), window());
    state.shell.focus_editor();
    ime::clear_session_for_test();
    let rev_before = buffer_revision(&state);
    ime::apply_ime_text(&mut state, None, "ni");
    let snap = ime::session_snapshot(&state).unwrap_or_else(|| panic!("session must start"));
    assert_eq!(snap.input, ActiveInput::Editor);
    assert!(
        snap.document.is_some(),
        "editor session records a document id"
    );
    assert!(snap.view.is_some(), "editor session records a view id");
    assert_eq!(snap.revision, rev_before, "session pins the start revision");
    assert_eq!(
        snap.replace_range,
        0..0,
        "caret replacement range at composition start"
    );
    // Preedit is display-only: buffer text and revision are untouched.
    assert_eq!(buffer_text(&state), "hello\n");
    assert_eq!(buffer_revision(&state), rev_before);
    // Switching the input surface cancels the stale session cleanly.
    state.shell.active_input = ActiveInput::Search;
    assert!(ime::reconcile_composition_target(&mut state));
    assert!(!state.ime_composing);
    assert!(state.ime_composition.is_none());
    assert!(ime::session_snapshot(&state).is_none());
    // Switching the active document (still an editor) also cancels.
    state.shell.active_input = ActiveInput::Editor;
    ime::apply_ime_text(&mut state, None, "hao");
    assert!(ime::session_snapshot(&state).is_some());
    let _ = state
        .controller
        .borrow_mut()
        .open_file("b.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(ime::reconcile_composition_target(&mut state));
    assert!(ime::session_snapshot(&state).is_none());
    assert!(!state.ime_composing);
    ime::clear_session_for_test();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn repeated_real_ime_commit_text_inserts_each_time() {
    let dir = temp_dir("dedup");
    let _ = fs::write(dir.join("d.txt"), "");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("d.txt").unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), window());
    state.shell.focus_editor();
    ime::clear_session_for_test();
    // Two identical real commits must both apply (no time-window / content dedup).
    assert!(commit_text(&mut state, "你好"));
    assert!(commit_text(&mut state, "你好"));
    assert_eq!(buffer_text(&state), "你好你好");
    ime::clear_session_for_test();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_ime_commit_is_one_undo_step() {
    let dir = temp_dir("undo");
    let _ = fs::write(dir.join("u.txt"), "");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("u.txt").unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), window());
    state.shell.focus_editor();
    ime::clear_session_for_test();
    // A confirmed phrase is one edit and exactly one undo step.
    assert!(commit_text(&mut state, "你好"));
    assert_eq!(buffer_text(&state), "你好");
    assert_eq!(state.controller.borrow_mut().undo_active(), Ok(true));
    assert_eq!(buffer_text(&state), "");
    ime::clear_session_for_test();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn terminal_preedit_stays_local_and_commit_reaches_pty() {
    use kode_terminal::driver::TerminalTransport;
    let dir = temp_dir("terminal");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb
        .terminal_slot_mut()
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("{e}"));
    wb.terminal_slot_mut().resize_active(40, 6);
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), window());
    state.shell.active_input = ActiveInput::Terminal;
    ime::clear_session_for_test();
    // Preedit is display-only: it never forwards bytes to the PTY.
    ime::apply_ime_text(&mut state, None, "nihao");
    assert!(state.ime_composing);
    {
        let wb = state.controller.borrow();
        let view = wb.terminal_slot().screen_view(6);
        assert!(
            !view.lines.iter().any(|line| line.contains("nihao")),
            "preedit must not reach the PTY before commit"
        );
    }
    // Committing forwards the confirmed text to the live PTY.
    assert!(super::super::pointer_terminal::handle_terminal_text_input(
        &mut state, "你好"
    ));
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut seen = false;
    while Instant::now() < deadline {
        {
            let mut wb = state.controller.borrow_mut();
            let _ = wb.terminal_slot_mut().poll_deltas();
            let view = wb.terminal_slot().screen_view(6);
            if view.lines.iter().any(|line| line.contains("你好")) {
                seen = true;
            }
        }
        if seen {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(seen, "committed text must reach the PTY mirror");
    ime::clear_session_for_test();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fold_aware_display_row_offset_matches_folding_map() {
    use crate::workbench_app::emit::editor::ime_preedit::display_row_offset;
    use kode_editor::FoldingMap;
    let mut map = FoldingMap::from_lines([
        "fn outer() {",
        "    let a = 1;",
        "    let b = 2;",
        "}",
        "after",
    ]);
    // Unfolded: every physical line is its own display row (caret line 5 -> row index 4).
    assert_eq!(display_row_offset(5, 0, &map), 4);
    assert!(map.fold(0), "outer function body must fold");
    // Caret on the header stays at the top display row.
    assert_eq!(display_row_offset(1, 0, &map), 0);
    // Caret on a hidden body line snaps to the collapsed header, never going negative.
    assert_eq!(
        display_row_offset(3, 0, &map),
        map.display_row(0).unwrap_or(0)
    );
    // Caret after the fold maps to a folded row strictly less than its physical row.
    let after_row = map.display_row(4).unwrap_or(u64::MAX);
    assert!(after_row < 4, "folding must remove hidden display rows");
    assert_eq!(display_row_offset(5, 0, &map), after_row);
    // Scrolling to that display row brings the same caret to the top.
    assert_eq!(display_row_offset(5, after_row, &map), 0);
}
