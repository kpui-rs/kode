// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for Wave 35 daily-driver editor ergonomics:
//! smart pairs, duplicate line/selection, move line(s) preserving selection, smart Home,
//! Commit-panel `Ctrl+D` isolation, and centered Go-to-Line viewport reveal.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::platform::PlatformEvent;
use kpui::types::WindowId;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::input::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_BACK, VK_DOWN, VK_HOME, VK_UP};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::search_quick_open::apply_quick_open_accept;
use crate::workbench_app::quick_open::QuickOpenAccept;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

const VK_D: u32 = 0x44;
const VK_Z: u32 = 0x5A;

fn temp_editor_state(label: &str, filename: &str, body: &str) -> (std::path::PathBuf, WorkbenchState) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w35-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(dir.join(filename), body).unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file(filename).unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.active_input = ActiveInput::Editor;
    state.shell.w6.explorer_tree_focused = false;
    (dir, state)
}

fn send_key(state: &mut WorkbenchState, vk: u32, mods: u16) {
    let _ = handle_platform_input(
        state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: mods,
        },
    );
}

fn send_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_platform_input(
        state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: text.to_owned(),
            from_ime: false,
        },
    );
}

#[test]
fn auto_pair_close_overtype_backspace_wrap_and_rust_lifetime() {
    let (dir, mut state) = temp_editor_state("pairs", "main.rs", "let x = foo;\nlet r: &");
    let end = state.controller.borrow().active_buffer().map_or(0, |b| b.len());
    // In Rust, typing `'` after `&` does not auto-close.
    state.controller.borrow_mut().place_cursor_at_byte(end, false);
    send_text(&mut state, "'");
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let x = foo;\nlet r: &'"
    );

    // Selecting `foo` and typing `(` wraps it with inner selection preserved; Undo restores cleanly.
    state.controller.borrow_mut().select_byte_range(8, 11);
    send_text(&mut state, "(");
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let x = (foo);\nlet r: &'"
    );
    assert_eq!(state.controller.borrow().active_selected_text().as_deref(), Some("foo"));
    send_key(&mut state, VK_Z, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let x = foo;\nlet r: &'"
    );

    // Typing `(` before `;` auto-closes `()`, typing `)` skips over, and Backspace deletes both.
    state.controller.borrow_mut().place_cursor_at_byte(11, false);
    send_text(&mut state, "(");
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let x = foo();\nlet r: &'"
    );
    send_key(&mut state, VK_BACK, 0);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let x = foo;\nlet r: &'"
    );
    send_text(&mut state, "[");
    send_text(&mut state, "]");
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let x = foo[];\nlet r: &'"
    );
    assert_eq!(state.controller.borrow().active_view_state().offset, 13);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ctrl_d_duplicates_line_or_selection_and_leaves_commit_panel_isolated() {
    let (dir, mut state) = temp_editor_state("dup", "main.rs", "let alpha = 1;\nlet beta = 2;\n");

    // Collapsed caret on col 6 duplicates whole line and keeps col 6 on copy.
    state.controller.borrow_mut().place_cursor_at_byte(6, false);
    send_key(&mut state, VK_D, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let alpha = 1;\nlet alpha = 1;\nlet beta = 2;\n"
    );
    assert_eq!(state.controller.borrow().active_view_state().offset, 15 + 6);
    send_key(&mut state, VK_Z, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let alpha = 1;\nlet beta = 2;\n"
    );

    // Partial inline selection `alpha` duplicates inline and keeps duplicate selected.
    state.controller.borrow_mut().select_byte_range(4, 9);
    send_key(&mut state, VK_D, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let alphaalpha = 1;\nlet beta = 2;\n"
    );
    assert_eq!(state.controller.borrow().active_selected_text().as_deref(), Some("alpha"));
    send_key(&mut state, VK_Z, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let alpha = 1;\nlet beta = 2;\n"
    );
    assert_eq!(state.controller.borrow().active_selected_text().as_deref(), Some("alpha"));

    // Focused Commit panel must never trigger Editor duplicate on Ctrl+D.
    state.shell.activate_panel(PanelId::Commit);
    state.shell.active_input = ActiveInput::Commit;
    send_key(&mut state, VK_D, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "let alpha = 1;\nlet beta = 2;\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn alt_shift_arrows_move_lines_preserving_column_selection_and_undo() {
    let (dir, mut state) = temp_editor_state("move", "main.rs", "zero\none_line\ntwo_line\nthree\n");

    // Caret inside `one_line` at col 4 moves down preserving col 4.
    state.controller.borrow_mut().place_cursor_at_byte(5 + 4, false);
    send_key(&mut state, VK_DOWN, MOD_ALT | MOD_SHIFT);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "zero\ntwo_line\none_line\nthree\n"
    );
    assert_eq!(state.controller.borrow().active_view_state().offset, 14 + 4);

    // Move multi-line selection (`two_line\none_line`) up atomically and undo restores selection.
    state.controller.borrow_mut().select_byte_range(5, 22);
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two_line\none_line")
    );
    send_key(&mut state, VK_UP, MOD_ALT | MOD_SHIFT);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "two_line\none_line\nzero\nthree\n"
    );
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two_line\none_line")
    );
    send_key(&mut state, VK_Z, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "zero\ntwo_line\none_line\nthree\n"
    );
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two_line\none_line")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn smart_home_toggles_indent_and_go_to_line_centers_viewport_and_clamps_col() {
    let body: String = (1..=120)
        .map(|i| format!("    let v_{i} = {i};\n"))
        .collect();
    let (dir, mut state) = temp_editor_state("home-goto", "big.rs", &body);
    state.controller.borrow_mut().set_viewport_metrics(30, 80);

    // Smart Home toggles between column 4 (first non-ws) and column 0.
    state.controller.borrow_mut().place_cursor_at_byte(10, false);
    send_key(&mut state, VK_HOME, 0);
    assert_eq!(state.controller.borrow().active_view_state().offset, 4);
    send_key(&mut state, VK_HOME, 0);
    assert_eq!(state.controller.borrow().active_view_state().offset, 0);

    // Go-to-Line centers line 60 vertically and clamps oversized col to end of line 60.
    apply_quick_open_accept(&mut state, QuickOpenAccept::GoToLine { line: 60, col: 999 })
        .unwrap_or_else(|e| panic!("goto line: {e}"));
    let vs = state.controller.borrow().active_view_state();
    assert_eq!(state.controller.borrow().cursor_line_1based(), 60);
    assert_eq!(state.shell.editor_scroll_line, vs.scroll_line);
    assert_eq!(vs.scroll_line, 44);
    assert_eq!(vs.scroll_line, 59 - 15);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ctrl_w_and_ctrl_shift_w_smart_extend_and_shrink_selection() {
    const VK_W: u32 = 0x57;
    let body = "fn demo() {\n    call(alpha, \"hi there\");\n}\n";
    let (dir, mut state) = temp_editor_state("smart-select", "main.rs", body);
    let caret = body.find("alpha").unwrap_or(0) as u64 + 2;
    state.controller.borrow_mut().place_cursor_at_byte(caret, false);

    let sel = |st: &WorkbenchState| st.controller.borrow().active_selected_text();

    send_key(&mut state, VK_W, MOD_CONTROL);
    assert_eq!(sel(&state).as_deref(), Some("alpha"));
    send_key(&mut state, VK_W, MOD_CONTROL);
    assert_eq!(sel(&state).as_deref(), Some("alpha, \"hi there\""));
    send_key(&mut state, VK_W, MOD_CONTROL);
    assert_eq!(sel(&state).as_deref(), Some("(alpha, \"hi there\")"));
    send_key(&mut state, VK_W, MOD_CONTROL);
    assert_eq!(sel(&state).as_deref(), Some("\n    call(alpha, \"hi there\");\n"));
    send_key(&mut state, VK_W, MOD_CONTROL);
    assert_eq!(sel(&state).as_deref(), Some("{\n    call(alpha, \"hi there\");\n}"));

    // Shrink unwinds step-by-step back to the exact original caret.
    send_key(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT);
    assert_eq!(sel(&state).as_deref(), Some("\n    call(alpha, \"hi there\");\n"));
    send_key(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT);
    assert_eq!(sel(&state).as_deref(), Some("(alpha, \"hi there\")"));
    send_key(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT);
    assert_eq!(sel(&state).as_deref(), Some("alpha, \"hi there\""));
    send_key(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT);
    assert_eq!(sel(&state).as_deref(), Some("alpha"));
    send_key(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT);
    assert_eq!(state.controller.borrow().active_view_state().selection_range(), None);
    assert_eq!(state.controller.borrow().active_view_state().offset, caret);

    // Manual caret movement clears prior shrink history.
    send_key(&mut state, VK_W, MOD_CONTROL);
    assert_eq!(sel(&state).as_deref(), Some("alpha"));
    state.controller.borrow_mut().place_cursor_at_byte(0, false);
    send_key(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT);
    assert_eq!(state.controller.borrow().active_view_state().offset, 0);
    assert_eq!(state.controller.borrow().active_view_state().selection_range(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn move_lines_crlf_no_eof_newline_multiline_repeat_and_single_undo() {
    let body = "one\r\ntwo\r\nthree";
    let (dir, mut state) = temp_editor_state("move-crlf", "main.rs", body);

    // Select lines `two\r\nthree` (EOF line without trailing newline).
    let start = body.find("two").unwrap_or(0) as u64;
    let end = body.len() as u64;
    state.controller.borrow_mut().select_byte_range(start, end);
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two\r\nthree")
    );

    send_key(&mut state, VK_UP, MOD_ALT | MOD_SHIFT);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "two\r\nthree\r\none"
    );
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two\r\nthree")
    );

    // Move back down preserves CRLF and selection without fusing lines.
    send_key(&mut state, VK_DOWN, MOD_ALT | MOD_SHIFT);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "one\r\ntwo\r\nthree"
    );
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two\r\nthree")
    );

    // Single Ctrl+Z reverts the down move atomically.
    send_key(&mut state, VK_Z, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "two\r\nthree\r\none"
    );
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two\r\nthree")
    );

    // Second Ctrl+Z reverts the up move atomically back to original.
    send_key(&mut state, VK_Z, MOD_CONTROL);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "one\r\ntwo\r\nthree"
    );
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("two\r\nthree")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
