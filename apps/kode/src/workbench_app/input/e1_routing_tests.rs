// @author kongweiguang
#![deny(unsafe_code)]

//! E1 routing priority, focus lifecycle, shortcut audit, and Esc layering regressions.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;

use super::focus;
use super::routing::{InputTarget, resolve_input_target};
use super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_ESCAPE, handle_platform_event};
use crate::keymap::default_effective_keymap;
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind};

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

const VK_SHIFT: u32 = 0x10;
const VK_1: u32 = 0x31;
const VK_0: u32 = 0x30;
const VK_6: u32 = 0x36;
const VK_7: u32 = 0x37;
const VK_9: u32 = 0x39;
const VK_B: u32 = 0x42;
const VK_D: u32 = 0x44;
const VK_E: u32 = 0x45;
const VK_F: u32 = 0x46;
const VK_G: u32 = 0x47;
const VK_J: u32 = 0x4A;
const VK_K: u32 = 0x4B;
const VK_N: u32 = 0x4E;
const VK_R: u32 = 0x52;
const VK_S: u32 = 0x53;
const VK_W: u32 = 0x57;
const VK_Y: u32 = 0x59;
const VK_Z: u32 = 0x5A;
const VK_F4: u32 = 0x73;
const VK_F12: u32 = 0x7B;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;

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
    if text.is_empty() {
        controller
            .new_untitled()
            .unwrap_or_else(|e| panic!("untitled {e}"));
    } else {
        controller
            .open_file("main.rs")
            .unwrap_or_else(|e| panic!("open {e}"));
        controller.select_all_active();
        controller
            .insert_text_at_cursor(text)
            .unwrap_or_else(|e| panic!("insert {e}"));
    }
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
fn resolve_input_target_enforces_fixed_priority_ladder() {
    let (mut state, dir) = new_state("priority", "alpha beta\n");
    assert_eq!(
        resolve_input_target(&state),
        InputTarget::TextSink(ActiveInput::Editor)
    );

    state.ime_composing = true;
    state.shell.w6.quick_open.open = true;
    assert_eq!(resolve_input_target(&state), InputTarget::ImeComposition);
    state.ime_composing = false;
    assert_eq!(
        resolve_input_target(&state),
        InputTarget::Overlay(super::overlay_dispatch::TopmostOverlay::QuickOpen)
    );
    state.shell.w6.quick_open.open = false;

    state.shell.activate_panel(PanelId::Search);
    state.shell.active_input = ActiveInput::Search;
    assert_eq!(
        resolve_input_target(&state),
        InputTarget::TextSink(ActiveInput::Search)
    );

    state.shell.active_input = ActiveInput::Editor;
    state.shell.left.active = PanelId::Project;
    state.shell.w6.explorer_tree_focused = true;
    assert_eq!(
        resolve_input_target(&state),
        InputTarget::Panel(PanelId::Project)
    );
    state.shell.w6.explorer_tree_focused = false;
    state
        .controller
        .try_borrow_mut()
        .unwrap()
        .set_diff_view_active(true);
    assert_eq!(resolve_input_target(&state), InputTarget::GlobalShortcut);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn idea_panel_shortcuts_focus_unfocused_open_panel_then_hide_when_focused() {
    let cases = [
        (VK_1, MOD_ALT, PanelId::Project, false),
        (VK_0, MOD_ALT, PanelId::Commit, true),
        (VK_K, MOD_CONTROL, PanelId::Commit, true),
        (VK_9, MOD_ALT, PanelId::Git, true),
        (VK_6, MOD_ALT, PanelId::Problems, true),
        (VK_7, MOD_ALT, PanelId::Outline, true),
        (VK_F12, MOD_ALT, PanelId::Terminal, true),
    ];
    for (vk, mods, panel, closes_on_second) in cases {
        let (mut state, dir) = new_state("panel-toggle", "alpha\n");
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        if panel == PanelId::Project {
            state.shell.left.open = true;
            state.shell.left.active = PanelId::Project;
        }
        assert!(handle_platform_event(&mut state, &key_down(vk, mods)));
        assert!(
            state.shell.is_active(panel),
            "first press focuses/open {panel:?}"
        );
        assert_eq!(
            focus::focused_shell_panel(&state.shell),
            Some(panel),
            "first press must focus the open unfocused panel"
        );
        assert!(handle_platform_event(&mut state, &key_down(vk, mods)));
        if closes_on_second {
            assert!(
                !state.shell.is_active(panel),
                "second press hides focused {panel:?}"
            );
        } else {
            assert!(
                !state.shell.left.open,
                "second press hides focused {panel:?}"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single sequential audit over the canonical IDEA shortcut list"
)]
fn idea_editor_and_search_shortcuts_audit() {
    let (mut state, dir) = new_state("shortcut-audit", "alpha beta\nalpha\n");
    // Ctrl+F -> find bar, Ctrl+R -> replace focused.
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_F, MOD_CONTROL)
    ));
    assert!(state.shell.w6.find_replace.open);
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_R, MOD_CONTROL)
    ));
    assert!(state.shell.w6.find_replace.replace_open);
    assert!(state.shell.w6.find_replace.focus_replace);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.w6.find_replace.open);

    // Ctrl+Shift+F / Ctrl+Shift+R open workspace search in replace mode.
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_F, MOD_CONTROL | MOD_SHIFT)
    ));
    assert!(state.shell.w6.find_in_files_open);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_R, MOD_CONTROL | MOD_SHIFT)
    ));
    assert!(state.shell.w6.find_in_files_open && state.shell.w6.find_in_files_replace);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    // Ctrl+G -> Go to Line quick open; Ctrl+Shift+N / Ctrl+E open file quick open.
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_G, MOD_CONTROL)
    ));
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::GoToLine);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_N, MOD_CONTROL | MOD_SHIFT)
    ));
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Files);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_E, MOD_CONTROL)
    ));
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Files);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    // Double Shift opens Quick Open through the DoubleShift detector.
    let now = super::esc_double_shift::event_now_ms();
    let _ = super::esc_double_shift::handle_shift_key_event(&mut state, VK_SHIFT, true, now);
    assert!(!super::esc_double_shift::handle_shift_key_event(
        &mut state,
        VK_SHIFT,
        false,
        now + 10
    ));
    let _ = super::esc_double_shift::handle_shift_key_event(&mut state, VK_SHIFT, true, now + 20);
    assert!(super::esc_double_shift::handle_shift_key_event(
        &mut state,
        VK_SHIFT,
        false,
        now + 30
    ));
    assert!(state.shell.w6.quick_open.open);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));

    // Under VS Code preset, Ctrl+D selects word (whole_word) and adds next occurrence;
    // Ctrl+Shift+D duplicates line.
    state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.jump_to_line_col(0, 0);
    }
    let before = buffer_text(&state);
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_D, MOD_CONTROL)
    ));
    let selected = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_selected_text());
    assert_eq!(selected.as_deref(), Some("alpha"));
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_D, MOD_CONTROL)
    ));
    assert_eq!(state.shell.w6.multi_cursor_count, 2);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::IntelliJIdea;
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_D, MOD_CONTROL | MOD_SHIFT)
    ));
    let after_dup = buffer_text(&state);
    assert_ne!(after_dup, before);
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_Y, MOD_CONTROL)
    ));
    assert_ne!(buffer_text(&state), after_dup);
    assert!(buffer_text(&state).contains("alpha beta"));
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_Z, MOD_CONTROL)
    ));
    // Ctrl+/ toggles line comment and Ctrl+Shift+Z redoes.
    assert!(handle_platform_event(
        &mut state,
        &key_down(0xBF, MOD_CONTROL)
    ));
    assert!(buffer_text(&state).contains("//"));
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_W, MOD_CONTROL)
    ));
    let has_selection = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.active_view_state().selection_range().is_some());
    assert!(has_selection, "Ctrl+W must extend selection");
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_B, MOD_CONTROL)
    ));
    let _ = handle_platform_event(&mut state, &key_down(VK_J, MOD_ALT));
    assert!(state.shell.w6.multi_cursor_count >= 2);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    // Ctrl+Alt+S toggles Settings; Ctrl+Alt+Left/Right must not corrupt doc.
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_S, MOD_CONTROL | MOD_ALT)
    ));
    assert!(state.shell.settings_open);
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_S, MOD_CONTROL | MOD_ALT)
    ));
    assert!(!state.shell.settings_open);
    let _ = handle_platform_event(&mut state, &key_down(VK_LEFT, MOD_CONTROL | MOD_ALT));
    let _ = handle_platform_event(&mut state, &key_down(VK_RIGHT, MOD_CONTROL | MOD_ALT));
    // Ctrl+F4 closes the active tab when a second tab exists.
    state
        .controller
        .try_borrow_mut()
        .unwrap()
        .new_untitled()
        .ok();
    let before_tabs = state
        .controller
        .try_borrow()
        .unwrap()
        .live_tab_view_ids()
        .len();
    assert!(handle_platform_event(
        &mut state,
        &key_down(VK_F4, MOD_CONTROL)
    ));
    let after_tabs = state
        .controller
        .try_borrow()
        .unwrap()
        .live_tab_view_ids()
        .len();
    assert_eq!(after_tabs, before_tabs - 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn default_keymap_has_zero_duplicate_or_conflict_chords() {
    assert!(default_effective_keymap().conflicts().is_empty());
    let mut seen = std::collections::BTreeSet::new();
    for binding in default_effective_keymap().bindings() {
        let key = format!("{:?}", binding.sequence());
        assert!(
            seen.insert(key.clone()),
            "duplicate default keybinding: {key}"
        );
    }
    // Every canonical default shortcut listed by E1 resolves through the shared keymap table.
    for command in [
        "search.everywhere",
        "quickopen.files",
        "quickopen.actions",
        "view.settings",
        "view.toggle_left_dock",
        "git.commit.toggle_panel",
        "git.log",
        "problems.current",
        "view.toggle_bottom_dock",
        "file.close_tab",
        "git.commit",
        "editor.duplicate_line",
        "lsp.goto_definition",
        "editor.delete_line",
        "editor.extend_selection",
        "editor.add_next_occurrence",
        "editor.find",
        "editor.replace",
        "editor.undo",
        "search.workspace",
        "search.replace_in_files",
        "quickopen.goto_line",
        "editor.reformat_code",
    ] {
        assert!(
            default_effective_keymap().shortcut_for(command).is_some(),
            "missing default binding for {command}"
        );
    }
}

#[test]
fn esc_unwinds_completion_popup_selection_then_editor_and_never_steals_terminal_esc() {
    let (mut state, dir) = new_state("esc-layers", "alpha beta\n");
    // Terminal owns Esc: never routed to popup/focus dismissal.
    state.shell.bottom.open = true;
    state.shell.bottom.active = PanelId::Terminal;
    state.shell.active_input = ActiveInput::Terminal;
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);
    assert!(state.shell.bottom.open && state.shell.bottom.active == PanelId::Terminal);
    // Move focus back to editor for layered Esc tests.
    state.shell.active_input = ActiveInput::Editor;

    // Completion sits above a popup and unwinds first.
    state
        .lsp_bridge
        .request_completion(vec![kode_lsp::CompletionEditItem::with_primary_edit(
            "alpha",
            kode_lsp::TextEdit::new(
                kode_lsp::Utf8Range::new(
                    kode_lsp::Utf8Position::new(0, 0),
                    kode_lsp::Utf8Position::new(0, 0),
                )
                .unwrap_or_else(|e| panic!("{e:?}")),
                "alpha",
            ),
        )]);
    state.shell.open_popup = Some(PopupKind::Project);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.lsp_bridge.completion().is_open());
    assert_eq!(state.shell.open_popup, Some(PopupKind::Project));
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert_eq!(state.shell.open_popup, None);

    // Multi-cursor transient selection unwinds before returning to the editor.
    state.shell.w6.multi_cursor_count = 2;
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
    assert_eq!(
        resolve_input_target(&state),
        InputTarget::TextSink(ActiveInput::Editor)
    );

    // IME composition owns Esc and the app must not consume it.
    state.ime_composing = true;
    assert!(!handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ctrl_slash_and_multiline_tab_dismiss_code_actions_and_edit_rust_lines() {
    use crate::workbench_app::lsp::real_ops::CodeActionEntry;
    let (mut state, dir) = new_state("ctrl-slash-tab", "fn a() {}\nfn b() {}\n");
    state.controller.borrow_mut().place_cursor_at_byte(0, false);
    let open_ca = |s: &mut WorkbenchState| {
        s.lsp_bridge.intel_mut().open_code_actions(vec![CodeActionEntry {
            title: "Rename unused".to_owned(),
            kind: Some("quickfix".to_owned()),
            plan: None,
        }]);
    };
    let text = |s: &WorkbenchState| s.controller.borrow().active_buffer_text().unwrap_or_default();
    let txt = |ch: &str| PlatformEvent::TextInput { window: WindowId::INVALID, text: ch.to_owned(), from_ime: false };

    open_ca(&mut state);
    assert!(handle_platform_event(&mut state, &key_down(0xBF, MOD_CONTROL)));
    assert!(handle_platform_event(&mut state, &txt("/")));
    assert!(!state.lsp_bridge.intel().code_actions.open);
    assert_eq!(text(&state), "// fn a() {}\nfn b() {}\n");
    assert!(handle_platform_event(&mut state, &key_down(0xBF, MOD_CONTROL)));
    assert!(handle_platform_event(&mut state, &txt("/")));
    assert_eq!(text(&state), "fn a() {}\nfn b() {}\n");

    open_ca(&mut state);
    state.controller.borrow_mut().select_byte_range(0, 15);
    assert!(handle_platform_event(&mut state, &key_down(0x09, 0)));
    assert!(!state.lsp_bridge.intel().code_actions.open);
    assert_eq!(text(&state), "    fn a() {}\n    fn b() {}\n");
    assert!(handle_platform_event(&mut state, &key_down(0x09, MOD_SHIFT)));
    assert_eq!(text(&state), "fn a() {}\nfn b() {}\n");
    let _ = fs::remove_dir_all(&dir);
}
