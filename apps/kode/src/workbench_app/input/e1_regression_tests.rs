// @author kongweiguang
#![deny(unsafe_code)]

//! E0-004 re-entrant thread-local `RefCell` regression and E0-033 Ctrl+R replace focus flow tests.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::SearchDirection;
use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;

use super::FindReplaceState;
use super::editor::ime_clipboard_wire;
use super::focus;
use super::routing;
use super::{
    MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_BACK, VK_ESCAPE, VK_RETURN, handle_platform_event,
};
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

const VK_A: u32 = 0x41;
const VK_F: u32 = 0x46;
const VK_R: u32 = 0x52;

fn temp_workspace(label: &str, text: &str) -> std::path::PathBuf {
    let seq = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-e0-{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir {e}"));
    fs::write(dir.join("main.rs"), text).unwrap_or_else(|e| panic!("write {e}"));
    dir
}

fn new_state(label: &str, text: &str) -> (WorkbenchState, std::path::PathBuf) {
    let dir = temp_workspace(label, text);
    let mut controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb {e}"));
    controller
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;
    state.shell.active_input = ActiveInput::Editor;
    (state, dir)
}

fn key_down(vk: u32, mods: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers: mods,
    }
}

fn type_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_platform_event(
        state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: text.to_owned(),
            from_ime: false,
        },
    );
}

fn buffer_text(state: &WorkbenchState) -> String {
    state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_buffer_text().ok())
        .unwrap_or_default()
}

#[test]
fn e0_004_ime_thread_local_reentrant_update_has_no_refcell_panic() {
    ime_clipboard_wire::clear_ime_state_for_test();
    ime_clipboard_wire::clear_cached_line_clipboard();
    ime_clipboard_wire::test_reentrant_ime_update();
    assert!(ime_clipboard_wire::is_ime_state_active());
    assert_eq!(
        ime_clipboard_wire::active_ime_preedit().as_deref(),
        Some("outer")
    );
    ime_clipboard_wire::clear_ime_state_for_test();
    assert!(!ime_clipboard_wire::is_ime_state_active());
}

#[test]
fn e0_004_explorer_rename_ctrl_a_typing_ime_esc_and_enter_never_panics() {
    let (mut state, dir) = new_state("rename", "fn main() {}\n");
    state.shell.left.open = true;
    state.shell.left.active = PanelId::Project;
    state.shell.w6.explorer_tree_focused = true;
    state.shell.active_input = ActiveInput::Editor;
    state.shell.w6.explorer_rename_prompt = Some(("main.rs".to_owned(), "main.rs".to_owned()));
    focus::reconcile_state_focus(&mut state);

    // Ctrl+A is captured by the modal and must not mutate the editor or panic.
    let before = buffer_text(&state);
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_A, MOD_CONTROL)
    ));
    type_text(&mut state, "x");
    assert_eq!(
        state
            .shell
            .w6
            .explorer_rename_prompt
            .as_ref()
            .map(|(_, draft)| draft.as_str()),
        Some("main.rsx")
    );
    // IME composition sync during modal typing remains safe and isolated from Undo.
    ime_clipboard_wire::sync_ime_composition(0, "ni", 0..2);
    assert!(ime_clipboard_wire::is_ime_state_active());
    ime_clipboard_wire::sync_ime_composition(0, "", 0..0);
    assert!(!ime_clipboard_wire::is_ime_state_active());
    assert!(handle_platform_event(&mut state, &key_down(VK_BACK, 0)));
    assert_eq!(buffer_text(&state), before);
    // Esc closes the modal and restores Explorer tree focus.
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(state.shell.w6.explorer_rename_prompt.is_none());
    assert!(state.shell.w6.explorer_tree_focused);

    // Re-open and press Enter: confirmation must complete without panicking.
    state.shell.w6.explorer_rename_prompt = Some(("main.rs".to_owned(), "main.rs".to_owned()));
    focus::reconcile_state_focus(&mut state);
    type_text(&mut state, "2");
    let _ = handle_platform_event(&mut state, &key_down(VK_RETURN, 0));
    assert!(state.shell.w6.explorer_rename_prompt.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e0_033_ctrl_f_query_ctrl_r_focus_replace_type_and_replace_all() {
    let (mut state, dir) = new_state("replace-all", "foo bar foo\n");
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_F, MOD_CONTROL)
    ));
    assert!(state.shell.w6.find_replace.open);
    assert_eq!(state.shell.active_input, ActiveInput::EditorFind);
    type_text(&mut state, "foo");
    assert_eq!(state.shell.w6.find_replace.query, "foo");
    assert!(state.shell.w6.find_replace.match_revision.is_some());

    // Ctrl+R while the find bar is open must move focus into the Replace field.
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_R, MOD_CONTROL)
    ));
    assert!(state.shell.w6.find_replace.replace_open);
    assert!(state.shell.w6.find_replace.focus_replace);
    type_text(&mut state, "baz");
    assert_eq!(state.shell.w6.find_replace.replacement, "baz");
    assert_eq!(state.shell.w6.find_replace.query, "foo");
    assert_eq!(buffer_text(&state), "foo bar foo\n");

    // Ctrl+Shift+Enter replaces all matches using the retained search revision.
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_RETURN, MOD_CONTROL | MOD_SHIFT)
    ));
    assert_eq!(buffer_text(&state), "baz bar baz\n");
    assert!(state.shell.w6.find_replace.error.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e0_033_replace_one_and_click_focus_replace_flow() {
    let (mut state, dir) = new_state("replace-one", "foo bar foo\n");
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_F, MOD_CONTROL)
    ));
    type_text(&mut state, "foo");
    assert!(state.shell.w6.find_replace.match_revision.is_some());

    // Simulate clicking the Replace input hit target.
    routing::focus_inline_replace(&mut state, true);
    assert!(state.shell.w6.find_replace.focus_replace);
    assert_eq!(state.shell.active_input, ActiveInput::EditorFind);
    assert!(state.shell.w6.find_replace.match_revision.is_some());
    type_text(&mut state, "baz");
    assert_eq!(state.shell.w6.find_replace.replacement, "baz");
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_RETURN, MOD_CONTROL)
    ));
    assert_eq!(buffer_text(&state), "baz bar foo\n");
    assert_eq!(state.shell.w6.find_replace.query, "foo");
    assert!(state.shell.w6.find_replace.error.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e0_033_replace_all_runs_pending_query_when_revision_was_cleared() {
    let (mut state, dir) = new_state("pending-query", "foo foo\n");
    let mut find = FindReplaceState {
        open: true,
        replace_open: true,
        focus_replace: true,
        query: "foo".to_owned(),
        replacement: "bar".to_owned(),
        ..FindReplaceState::default()
    };
    assert!(state.shell.w6.find_replace.match_revision.is_none());
    assert!(super::editor::replace_all_with_state(&mut state, &mut find));
    assert!(find.error.is_none());
    assert_eq!(buffer_text(&state), "bar bar\n");
    let _ = (
        SearchDirection::Forward,
        MOD_ALT,
        MOD_SHIFT,
        key_down(0x10, MOD_SHIFT),
    );
    let _ = fs::remove_dir_all(&dir);
}
