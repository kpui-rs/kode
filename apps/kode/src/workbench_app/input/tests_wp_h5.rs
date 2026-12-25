// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for WP-H5 (`BUG-H-G04`, `BUG-H-A04`, `BUG-H-A06`, `BUG-H-A07`).

use std::cell::RefCell;
use std::rc::Rc;

use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;

use super::{
    MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_ESCAPE, handle_platform_event,
};
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

const VK_0: u32 = 0x30;
const VK_1: u32 = 0x31;
const VK_6: u32 = 0x36;
const VK_7: u32 = 0x37;
const VK_9: u32 = 0x39;
const VK_SPACE: u32 = 0x20;
const VK_A: u32 = 0x41;
const VK_D: u32 = 0x44;
const VK_E: u32 = 0x45;
const VK_F: u32 = 0x46;
const VK_G: u32 = 0x47;
const VK_J: u32 = 0x4A;
const VK_N: u32 = 0x4E;
const VK_P: u32 = 0x50;
const VK_Q: u32 = 0x51;
const VK_R: u32 = 0x52;
const VK_S: u32 = 0x53;
const VK_Y: u32 = 0x59;
const VK_F12: u32 = 0x7B;

fn key_down(vk: u32, mods: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers: mods,
    }
}

fn new_state_with_rust_doc(contents: &str) -> WorkbenchState {
    let mut controller = KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
        .unwrap_or_else(|e| panic!("controller init failed: {e}"));
    controller
        .new_untitled()
        .unwrap_or_else(|e| panic!("new_untitled failed: {e}"));
    controller
        .insert_text_at_cursor(contents)
        .unwrap_or_else(|e| panic!("insert_text failed: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    state.shell.active_input = ActiveInput::Editor;
    state.shell.settings.workspace_trusted = true;
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;
    state
}

#[test]
fn ctrl_f_and_ctrl_r_open_find_card_even_from_non_editor_focus() {
    let mut state = new_state_with_rust_doc("fn alpha() {}\nfn beta() {}\n");
    state.shell.active_input = ActiveInput::Search;
    assert!(handle_platform_event(&mut state, &key_down(VK_F, MOD_CONTROL)));
    assert!(state.shell.w6.find_replace.open);
    assert!(!state.shell.w6.find_replace.replace_open);
    assert_eq!(state.shell.active_input, ActiveInput::EditorFind);

    // Esc closes Find card cleanly.
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.w6.find_replace.open);

    // Ctrl+R opens Replace expanded.
    assert!(handle_platform_event(&mut state, &key_down(VK_R, MOD_CONTROL)));
    assert!(state.shell.w6.find_replace.open);
    assert!(state.shell.w6.find_replace.replace_open);
}

#[test]
fn idea_quick_open_and_find_in_files_shortcuts_work() {
    let mut state = new_state_with_rust_doc("fn sample() {}\n");

    assert!(handle_platform_event(&mut state, &key_down(VK_A, MOD_CONTROL | MOD_SHIFT)));
    assert!(state.shell.w6.quick_open.open);
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Commands);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    assert!(handle_platform_event(&mut state, &key_down(VK_N, MOD_CONTROL | MOD_SHIFT)));
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Files);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    assert!(handle_platform_event(&mut state, &key_down(VK_E, MOD_CONTROL)));
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Files);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    assert!(handle_platform_event(&mut state, &key_down(VK_F12, MOD_CONTROL)));
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Symbols);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    assert!(handle_platform_event(&mut state, &key_down(VK_G, MOD_CONTROL)));
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::GoToLine);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    assert!(handle_platform_event(&mut state, &key_down(VK_F, MOD_CONTROL | MOD_SHIFT)));
    assert!(state.shell.w6.find_in_files_open);
    assert!(!state.shell.w6.find_in_files_replace);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.w6.find_in_files_open);

    assert!(handle_platform_event(&mut state, &key_down(VK_R, MOD_CONTROL | MOD_SHIFT)));
    assert!(state.shell.w6.find_in_files_open);
    assert!(state.shell.w6.find_in_files_replace);
}

#[test]
fn alt_panel_shortcuts_and_ctrl_alt_s_work_with_passive_notice_toast() {
    let mut state = new_state_with_rust_doc("let x = 1;\n");
    state.shell.notice = Some("passive toast".to_owned());

    assert!(handle_platform_event(&mut state, &key_down(VK_0, MOD_ALT)));
    assert!(state.shell.left.open && state.shell.left.active == PanelId::Commit);
    assert!(handle_platform_event(&mut state, &key_down(VK_1, MOD_ALT)));
    assert!(state.shell.left.open && state.shell.left.active == PanelId::Project);
    assert!(handle_platform_event(&mut state, &key_down(VK_9, MOD_ALT)));
    assert!(state.shell.bottom.open && state.shell.bottom.active == PanelId::Git);
    assert!(handle_platform_event(&mut state, &key_down(VK_6, MOD_ALT)));
    assert!(state.shell.bottom.open && state.shell.bottom.active == PanelId::Problems);
    assert!(handle_platform_event(&mut state, &key_down(VK_7, MOD_ALT)));
    assert!(state.shell.right.open && state.shell.right.active == PanelId::Outline);
    assert!(handle_platform_event(&mut state, &key_down(VK_F12, MOD_ALT)));
    assert!(state.shell.bottom.open && state.shell.bottom.active == PanelId::Terminal);

    assert!(handle_platform_event(&mut state, &key_down(VK_S, MOD_CONTROL | MOD_ALT)));
    assert!(state.shell.settings_open);
    assert!(handle_platform_event(&mut state, &key_down(VK_S, MOD_CONTROL | MOD_ALT)));
    assert!(!state.shell.settings_open);
}

#[test]
fn ctrl_d_duplicates_ctrl_y_deletes_and_alt_j_multi_cursor_esc_collapses() {
    let mut state = new_state_with_rust_doc("hello hello\nworld");
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.jump_to_line_col(0, 1);
    }

    assert!(handle_platform_event(&mut state, &key_down(VK_D, MOD_CONTROL)));
    let after_dup = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_buffer_text().ok())
        .unwrap_or_default();
    assert_eq!(after_dup.matches("hello hello").count(), 2);

    assert!(handle_platform_event(&mut state, &key_down(VK_Y, MOD_CONTROL)));
    let after_del = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_buffer_text().ok())
        .unwrap_or_default();
    assert_eq!(after_del.matches("hello hello").count(), 1);

    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.jump_to_line_col(0, 1);
    }
    assert!(handle_platform_event(&mut state, &key_down(VK_J, MOD_ALT)));
    assert!(state.shell.w6.multi_cursor_count >= 2);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
}

#[test]
fn lsp_shortcuts_populate_real_local_completion_hover_and_signature_help() {
    let src = "/// Adds two numbers together.\nfn compute_sum(alpha: i32, beta: i32) -> i32 { alpha + beta }\nfn caller() { compute_sum(1, 2) }\n";
    let mut state = new_state_with_rust_doc(src);

    // Move caret inside `compute_sum` definition on line 2 (0-based line 1, col 5).
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.jump_to_line_col(1, 5);
    }
    assert!(handle_platform_event(&mut state, &key_down(VK_Q, MOD_CONTROL)));
    let hover_text = state
        .lsp_bridge
        .active_hover()
        .map(|h| format!("{:?}", h.card.blocks))
        .unwrap_or_default();
    assert!(!hover_text.contains("Quick Documentation at"), "hardcoded placeholder leaked: {hover_text}");
    assert!(hover_text.contains("Adds two numbers") || hover_text.contains("compute_sum"));

    // Move caret near end of `caller` call `compute_sum(1, 2` (line 3, inside 2nd param).
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.jump_to_line_col(2, 30);
    }
    assert!(handle_platform_event(&mut state, &key_down(VK_P, MOD_CONTROL)));
    let sig_state = state.lsp_bridge.signature_help();
    assert!(!sig_state.signatures.is_empty());
    assert!(sig_state.signatures[0].contains("compute_sum"));
    assert_eq!(sig_state.active_parameter, 1);

    // Trigger Ctrl+Space completion in trusted workspace.
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.jump_to_line_col(2, 18);
    }
    assert!(handle_platform_event(&mut state, &key_down(VK_SPACE, MOD_CONTROL)));
    assert!(state.lsp_bridge.completion().is_open());
}
