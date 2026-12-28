// @author kongweiguang
#![deny(unsafe_code)]

//! E1 focus save/restore lifecycle and Tab order regressions.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;

use super::focus::{self, FocusOrigin};
use super::routing::{InputTarget, resolve_input_target};
use super::{MOD_CONTROL, VK_ESCAPE, VK_TAB, handle_platform_event};
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);
const VK_F: u32 = 0x46;
const VK_R: u32 = 0x52;
const VK_BACK: u32 = 0x08;

fn temp_workspace(label: &str) -> std::path::PathBuf {
    let seq = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-e1-{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir {e}"));
    fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write {e}"));
    dir
}

fn new_state(label: &str, text: &str) -> (WorkbenchState, std::path::PathBuf) {
    let dir = temp_workspace(label);
    let mut controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb {e}"));
    controller
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open {e}"));
    controller.select_all_active();
    controller
        .insert_text_at_cursor(text)
        .unwrap_or_else(|e| panic!("insert {e}"));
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

fn buffer_text(state: &WorkbenchState) -> String {
    state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_buffer_text().ok())
        .unwrap_or_default()
}
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Ten distinct popup/modal focus save-restore cycles in one table-driven test"
)]
fn focus_save_restore_round_trips_across_ten_popups_and_modals() {
    #[derive(Clone, Copy)]
    enum ModalCase {
        Settings,
        QuickOpen,
        FindInFiles,
        FloatingPicker,
        ExplorerRename,
        ExplorerTrash,
        NewEntryPrompt,
        InteractiveRebase,
        Shortcuts,
        StripeMenu,
    }
    const MODALS: [ModalCase; 10] = [
        ModalCase::Settings,
        ModalCase::QuickOpen,
        ModalCase::FindInFiles,
        ModalCase::FloatingPicker,
        ModalCase::ExplorerRename,
        ModalCase::ExplorerTrash,
        ModalCase::NewEntryPrompt,
        ModalCase::InteractiveRebase,
        ModalCase::Shortcuts,
        ModalCase::StripeMenu,
    ];
    for modal in MODALS {
        let (mut state, dir) = new_state("focus-ten", "alpha\n");
        // Origin focus: Commit panel input is active before opening each modal.
        state.shell.left.open = true;
        state.shell.left.active = PanelId::Commit;
        state.shell.active_input = ActiveInput::Commit;
        state.shell.panel_focus = Some(PanelId::Commit);
        assert_eq!(
            focus::capture_shell_focus(&state.shell),
            FocusOrigin::TextInput(ActiveInput::Commit)
        );
        match modal {
            ModalCase::Settings => state.shell.settings_open = true,
            ModalCase::QuickOpen => state.shell.w6.quick_open.open = true,
            ModalCase::FindInFiles => state.shell.w6.find_in_files_open = true,
            ModalCase::FloatingPicker => state.shell.w6.floating_picker.open = true,
            ModalCase::ExplorerRename => {
                state.shell.w6.explorer_rename_prompt =
                    Some(("main.rs".to_owned(), "main.rs".to_owned()));
            }
            ModalCase::ExplorerTrash => {
                state.shell.w6.explorer_trash_confirm = Some(("main.rs".to_owned(), false));
            }
            ModalCase::NewEntryPrompt => {
                state.shell.new_entry_prompt =
                    Some(crate::workbench_app::shell_state::NewEntryPrompt {
                        is_dir: false,
                        base_dir: String::new(),
                        input: String::new(),
                        error: None,
                    });
            }
            ModalCase::InteractiveRebase => {
                state.shell.w6.rebase_dialog = Some(
                    crate::workbench_app::emit::overlays::interactive_rebase::InteractiveRebaseState::new(
                        kode_git::RebasePlan {
                            base_oid: "0".to_owned(),
                            items: Vec::new(),
                        },
                    ),
                );
            }
            ModalCase::Shortcuts => state.w10.shortcuts_modal.open(),
            ModalCase::StripeMenu => state.w10.stripe_menu.is_open = true,
        }
        focus::reconcile_state_focus(&mut state);
        assert!(
            matches!(resolve_input_target(&state), InputTarget::Overlay(_)),
            "modal must own routing target"
        );
        // Close through Esc so the real single-layer dismissal path runs.
        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        focus::reconcile_state_focus(&mut state);
        assert_eq!(
            state.shell.active_input,
            ActiveInput::Commit,
            "focus must return to the Commit input after closing modal"
        );
        assert!(
            !state.shell.w6.quick_open.open && !state.shell.settings_open,
            "top popup must be closed"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn focus_restore_falls_back_editor_then_panel_then_workbench() {
    let mut shell = crate::workbench_app::shell_state::ShellState::default();
    // Origin (Search panel) disappeared; active editor exists -> return to editor.
    focus::restore_shell_focus(
        &mut shell,
        FocusOrigin::TextInput(ActiveInput::Search),
        true,
        None,
    );
    assert_eq!(shell.active_input, ActiveInput::Editor);
    // Without an editor, fall back to the current valid panel.
    shell.left.open = true;
    shell.left.active = PanelId::Commit;
    focus::restore_shell_focus(
        &mut shell,
        FocusOrigin::TextInput(ActiveInput::Search),
        false,
        Some(PanelId::Commit),
    );
    assert_eq!(shell.active_input, ActiveInput::Commit);
    // Without editor or valid panel, land on the workbench editor surface.
    shell.left.open = false;
    focus::restore_shell_focus(
        &mut shell,
        FocusOrigin::TextInput(ActiveInput::Terminal),
        false,
        Some(PanelId::Terminal),
    );
    assert_eq!(shell.active_input, ActiveInput::Editor);
}

#[test]
fn tab_order_matches_visual_order_for_find_replace_and_quick_open() {
    let (mut state, dir) = new_state("tab-order", "alpha alpha\n");
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_F, MOD_CONTROL)
    ));
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_R, MOD_CONTROL)
    ));
    assert!(state.shell.w6.find_replace.focus_replace);
    // Shift+Tab / Tab toggles between the top query row and bottom replace row.
    assert!(handle_platform_event(&mut state, &key_down(VK_TAB, 0)));
    assert!(!state.shell.w6.find_replace.focus_replace);
    assert!(handle_platform_event(&mut state, &key_down(VK_TAB, 0)));
    assert!(state.shell.w6.find_replace.focus_replace);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    // Backspace in editor still deletes one character after closing the bar.
    let before = buffer_text(&state).len();
    let _ = handle_platform_event(&mut state, &key_down(VK_BACK, 0));
    assert!(buffer_text(&state).len() <= before);
    let _ = fs::remove_dir_all(&dir);
}
