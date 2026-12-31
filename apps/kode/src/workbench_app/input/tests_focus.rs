// @author kongweiguang
#![deny(unsafe_code)]

//! W6 focus/pointer regression tests: the canonical `focus_editor` transition and spatial
//! hit-test-first focus transfer for editor pointer interactions.
//!
//! These exercise the production helpers that run *after* spatial resolution has decided whether
//! the pointer landed inside the editor, so they stay deterministic without committing a frame.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::prelude::{CaptureRequest, Point, Px, WindowId};

use super::editor::EditorPointerTarget;
use super::editor::handle_horizontal_wheel;
use super::filter::editor_owns_input;
use super::pointer_bridge::{PointerBridgeState, try_editor_primary_target};
use super::pointer_terminal::handle_editor_secondary_target;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

fn temp_state(tag: &str, body: &str) -> (PathBuf, WorkbenchState) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w6-focus-{tag}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    fs::write(dir.join("doc.txt"), body).unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb failed: {e}"));
    wb.open_file("doc.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    wb.set_viewport_metrics(30, 120);
    let state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    (dir, state)
}

fn code_line(line_number: u64) -> EditorPointerTarget {
    EditorPointerTarget::CodeLine {
        line_number,
        byte_in_line: Some(0),
        rel_x_px: None,
        seg_idx: 0,
    }
}

#[test]
fn focus_editor_clears_competing_focus_owners_and_grants_editor_input() {
    let (dir, mut state) = temp_state("helper", "alpha\nbeta\n");
    state.shell.active_input = ActiveInput::Commit;
    state.shell.w6.explorer_tree_focused = true;
    state.shell.w6.explorer_filter_focused = true;
    state.shell.panel_focus = Some(PanelId::Project);

    state.shell.focus_editor();

    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert!(!state.shell.w6.explorer_tree_focused);
    assert!(!state.shell.w6.explorer_filter_focused);
    assert!(state.shell.panel_focus.is_none());
    assert!(
        editor_owns_input(&state),
        "focus_editor must grant editor_owns_input when a document is active"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn right_click_inside_editor_when_explorer_focused_transfers_focus_and_opens_menu() {
    let (dir, mut state) = temp_state("sec-explorer", "alpha\nbeta\ngamma\n");
    state.shell.w6.explorer_tree_focused = true;
    state.shell.panel_focus = Some(PanelId::Project);

    let opened =
        handle_editor_secondary_target(&mut state, code_line(2), Point::new(Px(120.0), Px(40.0)));

    assert!(
        opened,
        "right-click on an editor row must open the context menu"
    );
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert!(!state.shell.w6.explorer_tree_focused);
    assert_eq!(
        state.shell.w6.editor_context_menu,
        Some((120.0, 40.0)),
        "context menu must anchor at the click point"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn right_click_inside_editor_when_terminal_focused_transfers_focus_and_opens_menu() {
    let (dir, mut state) = temp_state("sec-terminal", "alpha\nbeta\ngamma\n");
    state.shell.active_input = ActiveInput::Terminal;

    let opened =
        handle_editor_secondary_target(&mut state, code_line(3), Point::new(Px(80.0), Px(60.0)));

    assert!(opened);
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert!(state.shell.w6.editor_context_menu.is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn left_click_inside_editor_when_terminal_focused_transfers_focus_and_places_caret() {
    let (dir, mut state) = temp_state("pri-terminal", "alpha\nbeta\ngamma\n");
    state.shell.active_input = ActiveInput::Terminal;
    state.controller.borrow_mut().place_cursor_at_byte(0, false);
    let mut bridge = PointerBridgeState::new();
    let mut capture = CaptureRequest::Keep;

    let handled = try_editor_primary_target(
        &mut state,
        &mut bridge,
        1000,
        Point::new(Px(10.0), Px(40.0)),
        code_line(3),
        &mut capture,
    );

    assert!(
        handled,
        "left-click on an editor row must be consumed by the editor"
    );
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert!(!state.shell.w6.explorer_tree_focused);
    let view = state.controller.borrow().active_view_state();
    assert_eq!(view.offset, 11, "caret must move to the start of line 3");
    assert!(
        view.selection_range().is_none(),
        "a single click places a caret, not a selection"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn right_click_outside_editor_returns_false_and_keeps_explorer_focus() {
    let (dir, mut state) = temp_state("sec-outside", "alpha\n");
    state.shell.w6.explorer_tree_focused = true;
    state.shell.panel_focus = Some(PanelId::Project);

    let opened = handle_editor_secondary_target(
        &mut state,
        EditorPointerTarget::Outside,
        Point::new(Px(5.0), Px(5.0)),
    );

    assert!(
        !opened,
        "a click outside the editor must not open the context menu"
    );
    assert!(
        state.shell.w6.explorer_tree_focused,
        "an outside click must not steal keyboard focus from the Explorer"
    );
    assert!(state.shell.w6.editor_context_menu.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn shift_wheel_over_editor_scrolls_horizontally_even_with_explorer_keyboard_focus() {
    let (dir, mut state) = temp_state("wheel", "alpha\nbeta\n");
    state.shell.w6.explorer_tree_focused = true;
    let before = state.controller.borrow().active_view_state().scroll_col;

    let changed = handle_horizontal_wheel(&mut state, -120.0);

    let after = state.controller.borrow().active_view_state().scroll_col;
    assert!(
        changed && after > before,
        "Shift+Wheel over the editor must scroll horizontally despite Explorer focus \
         (before={before}, after={after})"
    );
    let _ = fs::remove_dir_all(&dir);
}
