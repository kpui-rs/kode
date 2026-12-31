// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical default Windows desktop IDE workbench shortcuts (`kode/10` section 4.4).

use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_ESCAPE};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

const VK_0: u32 = 0x30;
const VK_1: u32 = 0x31;
const VK_6: u32 = 0x36;
const VK_7: u32 = 0x37;
const VK_9: u32 = 0x39;
const VK_F: u32 = 0x46;
const VK_H: u32 = 0x48;
const VK_J: u32 = 0x4A;
const VK_K: u32 = 0x4B;
const VK_M: u32 = 0x4D;
const VK_R: u32 = 0x52;
const VK_S: u32 = 0x53;
const VK_F12: u32 = 0x7B;

/// Routes both Settings chords through the same session lifecycle as menu actions.
pub(super) fn handle_settings_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    let matches = (virtual_key == super::VK_OEM_COMMA && exact == MOD_CONTROL)
        || (virtual_key == VK_S && exact == (MOD_CONTROL | MOD_ALT));
    if !matches
        || state.ime_composing
        || super::has_pending_close(state)
        || (!state.shell.settings_open && super::has_blocking_overlay(state))
    {
        return false;
    }
    state.shell.suppress_ctrl_char = Some(if virtual_key == VK_S { 's' } else { ',' });
    if state.shell.settings_open {
        crate::workbench_app::messages::settings_h3::settings_draft::cancel(state);
    } else {
        crate::workbench_app::messages::settings_h3::settings_draft::open(state);
    }
    true
}

/// Dispatches global desktop IDE shortcuts (`Alt+1/0/9/6/7/F12`, `Ctrl+Alt+S`, `Ctrl+Shift+F/R/S`,
/// `Ctrl+K`, `Ctrl+F4`, `Ctrl+E`, `Alt+J`, `Shift+Esc`, `Ctrl+Shift+F12`).
///
/// Passive Notice toasts never block these shortcuts.
pub(super) fn try_handle_workbench_shortcut(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if exact == MOD_ALT {
        return handle_alt_tool_shortcut(state, virtual_key);
    }
    if exact == (MOD_CONTROL | MOD_SHIFT) {
        return handle_ctrl_shift_shortcut(state, virtual_key);
    }
    if exact == (MOD_CONTROL | MOD_SHIFT | MOD_ALT)
        && virtual_key == VK_J
        && super::filter::editor_owns_input(state)
    {
        return super::editor::p7_keys::handle_select_all_occurrences_with_suppress(state, 'j');
    }
    if exact == MOD_SHIFT && virtual_key == VK_ESCAPE {
        return Some(hide_active_tool_window(state));
    }
    if exact == MOD_CONTROL {
        return handle_ctrl_workbench_shortcut(state, virtual_key);
    }
    None
}

fn handle_alt_tool_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_1 => Some(toggle_left_panel(state, PanelId::Project)),
        VK_0 => Some(toggle_left_panel(state, PanelId::Commit)),
        VK_9 => Some(toggle_bottom_panel(state, PanelId::Git)),
        VK_6 => Some(toggle_bottom_panel(state, PanelId::Problems)),
        VK_7 => Some(toggle_right_panel(state, PanelId::Outline)),
        VK_F12 => Some(toggle_bottom_panel(state, PanelId::Terminal)),
        VK_J if super::filter::editor_owns_input(state) => {
            let extra_c = state.shell.w6.editor_extra_carets.clone();
            let extra_s = state.shell.w6.editor_extra_selections.clone();
            let res = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "editor busy".to_string())
                .and_then(|mut c| {
                    c.ensure_active_selection_set(&extra_c, &extra_s);
                    c.add_next_occurrence_mc_tuple()
                });
            match res {
                Ok((_, proj)) => {
                    super::editor::edit_entry::sync_mc_projection(state, proj);
                }
                Err(error) => {
                    state.shell.notice = Some(error);
                }
            }
            Some(true)
        }
        _ => None,
    }
}

fn handle_ctrl_shift_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_F => {
            state.shell.suppress_ctrl_char = Some('f');
            open_find_in_files_modal(state, false);
            Some(true)
        }
        VK_R | VK_H => {
            state.shell.suppress_ctrl_char = Some(if virtual_key == VK_H { 'h' } else { 'r' });
            state.shell.w6.search_view.replace.expanded = true;
            open_find_in_files_modal(state, true);
            Some(true)
        }
        VK_M if super::filter::editor_owns_input(state) => {
            Some(jump_to_matching_bracket(state, 'm'))
        }
        VK_S => {
            state.shell.suppress_ctrl_char = Some('s');
            Some(super::with_notice(state, |c| {
                c.save_dirty_file_backed_documents().map(|_| ())
            }))
        }
        VK_F12 => {
            // Hide or restore all tool windows so editor maximizes cleanly.
            let any_open =
                state.shell.left.open || state.shell.right.open || state.shell.bottom.open;
            if any_open {
                state.shell.left.open = false;
                state.shell.right.open = false;
                state.shell.bottom.open = false;
            } else {
                state.shell.left.open = true;
                state.shell.right.open = true;
                state.shell.bottom.open = true;
            }
            state.shell.reconcile_active_input();
            Some(true)
        }
        _ => None,
    }
}

/// Opens only the floating Find/Replace in Files modal without disturbing the left sidebar dock.
fn open_find_in_files_modal(state: &mut WorkbenchState, replace_mode: bool) {
    use crate::search_panel::modal_state::SearchModalField;
    state.shell.w6.find_in_files_open = true;
    state.shell.w6.find_in_files_replace = replace_mode;
    let modal = &mut state.shell.w6.search_view.modal;
    modal.focused_field = SearchModalField::Query;
    modal.query_input.sync_from_external(&state.shell.search_query);
    state.shell.active_input = ActiveInput::Search;
}

fn handle_ctrl_workbench_shortcut(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_K => {
            state.shell.suppress_ctrl_char = Some('k');
            Some(toggle_left_panel(state, PanelId::Commit))
        }
        _ => None,
    }
}

/// Jumps to the matching bracket pair and records navigation history so `Ctrl+Alt+Left` returns.
pub(crate) fn jump_to_matching_bracket(state: &mut WorkbenchState, suppress_ch: char) -> bool {
    state.shell.suppress_ctrl_char = Some(suppress_ch);
    let has_match = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.matching_bracket_for_active().is_some());
    if !has_match {
        return false;
    }
    super::tabs::nav::record_nav_location(state);
    super::with_notice(state, |c| c.jump_to_matching_bracket_active().map(|_| ()))
}

fn toggle_left_panel(state: &mut WorkbenchState, panel: PanelId) -> bool {
    super::focus::toggle_panel_focus_rule(state, panel);
    true
}

fn toggle_bottom_panel(state: &mut WorkbenchState, panel: PanelId) -> bool {
    super::focus::toggle_panel_focus_rule(state, panel);
    true
}

fn toggle_right_panel(state: &mut WorkbenchState, panel: PanelId) -> bool {
    super::focus::toggle_panel_focus_rule(state, panel);
    true
}

fn hide_active_tool_window(state: &mut WorkbenchState) -> bool {
    match state.shell.active_input {
        ActiveInput::Terminal => {
            if let Ok(c) = state.controller.try_borrow() {
                c.detach_terminal_view();
            }
            state.shell.bottom.open = false;
        }
        ActiveInput::Search | ActiveInput::Commit => {
            state.shell.left.open = false;
        }
        ActiveInput::GitLogFilter => {
            state.shell.bottom.open = false;
        }
        _ if state.shell.right.open => {
            state.shell.right.open = false;
        }
        _ => return false,
    }
    state.shell.reconcile_active_input();
    true
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kpui::platform::PlatformEvent;
    use kpui::types::WindowId;

    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::input::{MOD_CONTROL, MOD_SHIFT, handle_platform_event};
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::ActiveInput;

    #[test]
    fn ctrl_shift_s_saves_both_active_and_inactive_dirty_file_tabs() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-save-all-{}-{nonce}", std::process::id()));
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let lib_path = src.join("lib.rs");
        let main_path = src.join("main.rs");
        std::fs::write(&lib_path, "pub fn old_name() {}\n")
            .unwrap_or_else(|e| panic!("write lib: {e}"));
        std::fs::write(&main_path, "fn main() { old_name(); }\n")
            .unwrap_or_else(|e| panic!("write main: {e}"));

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("src/lib.rs").unwrap_or_else(|e| panic!("open lib: {e}"));
        let lib_len = wb.active_tab().map_or(0, |t| t.buffer().len());
        wb.open_file("src/main.rs").unwrap_or_else(|e| panic!("open main: {e}"));
        let main_len = wb.active_tab().map_or(0, |t| t.buffer().len());
        // Apply a cross-file rename to both open buffers so lib.rs is inactive and main.rs is active.
        let plan = crate::workbench_app::lsp::real_ops::PendingRenamePlan {
            files: vec![
                (
                    lib_path.to_string_lossy().replace('\\', "/"),
                    vec![kode_lsp::TextEdit::new(
                        kode_lsp::Utf8Range::new(
                            kode_lsp::Utf8Position::new(0, 0),
                            kode_lsp::Utf8Position::new(0, lib_len as usize - 1),
                        )
                        .unwrap_or_else(|e| panic!("range: {e:?}")),
                        "pub fn new_name() {}",
                    )],
                ),
                (
                    main_path.to_string_lossy().replace('\\', "/"),
                    vec![kode_lsp::TextEdit::new(
                        kode_lsp::Utf8Range::new(
                            kode_lsp::Utf8Position::new(0, 0),
                            kode_lsp::Utf8Position::new(0, main_len as usize - 1),
                        )
                        .unwrap_or_else(|e| panic!("range: {e:?}")),
                        "fn main() { new_name(); }",
                    )],
                ),
            ],
        };
        let count = wb
            .lsp_apply_pending_rename(&plan)
            .unwrap_or_else(|e| panic!("rename: {e}"));
        assert_eq!(count, 2);

        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        assert_eq!(state.controller.borrow().evaluate_close().dirty_documents().len(), 2);

        let ctrl_shift_s = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x53,
            pressed: true,
            modifiers: MOD_CONTROL | MOD_SHIFT,
        };
        assert!(handle_platform_event(&mut state, &ctrl_shift_s));
        assert_eq!(state.shell.suppress_ctrl_char, Some('s'));
        assert!(state.controller.borrow().evaluate_close().dirty_documents().is_empty());
        assert_eq!(
            std::fs::read_to_string(&lib_path).unwrap_or_default(),
            "pub fn new_name() {}\n"
        );
        assert_eq!(
            std::fs::read_to_string(&main_path).unwrap_or_default(),
            "fn main() { new_name(); }\n"
        );
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vscode_preset_ctrl_shift_s_saves_both_active_and_inactive_dirty_tabs() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir()
            .join(format!("kode-save-all-vsc-{}-{nonce}", std::process::id()));
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let lib_path = src.join("lib.rs");
        let main_path = src.join("main.rs");
        std::fs::write(&lib_path, "pub fn a() {}\n").unwrap_or_else(|e| panic!("write lib: {e}"));
        std::fs::write(&main_path, "fn main() { a(); }\n")
            .unwrap_or_else(|e| panic!("write main: {e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("src/lib.rs").unwrap_or_else(|e| panic!("open lib: {e}"));
        wb.open_file("src/main.rs").unwrap_or_else(|e| panic!("open main: {e}"));
        let plan = crate::workbench_app::lsp::real_ops::PendingRenamePlan {
            files: vec![
                (
                    lib_path.to_string_lossy().replace('\\', "/"),
                    vec![kode_lsp::TextEdit::new(
                        kode_lsp::Utf8Range::new(
                            kode_lsp::Utf8Position::new(0, 7),
                            kode_lsp::Utf8Position::new(0, 8),
                        )
                        .unwrap_or_else(|e| panic!("range: {e:?}")),
                        "b",
                    )],
                ),
                (
                    main_path.to_string_lossy().replace('\\', "/"),
                    vec![kode_lsp::TextEdit::new(
                        kode_lsp::Utf8Range::new(
                            kode_lsp::Utf8Position::new(0, 12),
                            kode_lsp::Utf8Position::new(0, 13),
                        )
                        .unwrap_or_else(|e| panic!("range: {e:?}")),
                        "b",
                    )],
                ),
            ],
        };
        assert_eq!(wb.lsp_apply_pending_rename(&plan), Ok(2));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
        let ctrl_shift_s = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x53,
            pressed: true,
            modifiers: MOD_CONTROL | MOD_SHIFT,
        };
        assert!(handle_platform_event(&mut state, &ctrl_shift_s));
        assert!(state.controller.borrow().evaluate_close().dirty_documents().is_empty());
        assert_eq!(std::fs::read_to_string(&lib_path).unwrap_or_default(), "pub fn b() {}\n");
        assert_eq!(std::fs::read_to_string(&main_path).unwrap_or_default(), "fn main() { b(); }\n");
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_editor_state(tag: &str, content: &str) -> (WorkbenchState, std::path::PathBuf) {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-{tag}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        std::fs::write(dir.join("main.rs"), content).unwrap_or_else(|e| panic!("write: {e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("main.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        (state, dir)
    }

    fn key_down(vk: u32, mods: u16) -> PlatformEvent {
        PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: vk, pressed: true, modifiers: mods }
    }

    #[test]
    fn alt_j_steps_and_wraps_and_ctrl_shift_alt_j_selects_all_occurrences() {
        use crate::workbench_app::input::MOD_ALT;
        let text = "let foo = 1;\nlet bar = foo;\nlet baz = foo;\n";
        let (mut state, dir) = temp_editor_state("mc-alt-j", text);
        // Place caret on the second `foo` so Alt+J wraps back to the first `foo`.
        let second_foo = text.find("bar = foo").unwrap_or(0) + 6;
        state.controller.borrow_mut().place_cursor_at_byte(second_foo as u64, false);

        assert!(handle_platform_event(&mut state, &key_down(super::VK_J, MOD_ALT)));
        assert_eq!(state.shell.w6.multi_cursor_count, 1);
        assert!(handle_platform_event(&mut state, &key_down(super::VK_J, MOD_ALT)));
        assert_eq!(state.shell.w6.multi_cursor_count, 2);
        assert!(handle_platform_event(&mut state, &key_down(super::VK_J, MOD_ALT)));
        assert_eq!(state.shell.w6.multi_cursor_count, 3);
        // No more occurrences left: stays at 3.
        assert!(handle_platform_event(&mut state, &key_down(super::VK_J, MOD_ALT)));
        assert_eq!(state.shell.w6.multi_cursor_count, 3);

        // Collapse and test Ctrl+Shift+Alt+J select-all.
        let first_foo = text.find("foo").unwrap_or(0);
        let proj = state.controller.borrow_mut().collapse_multicursor_mc().into_tuple();
        crate::workbench_app::input::editor::edit_entry::sync_mc_projection(&mut state, proj);
        state.controller.borrow_mut().place_cursor_at_byte(first_foo as u64, false);
        assert!(handle_platform_event(&mut state, &key_down(super::VK_J, MOD_CONTROL | MOD_SHIFT | MOD_ALT)));
        assert_eq!(state.shell.w6.multi_cursor_count, 3);
        assert_eq!(state.shell.w6.editor_extra_selections.len(), 2);
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multicursor_ctrl_d_duplicates_inline_and_lines_with_single_step_undo() {
        use crate::workbench_app::input::MOD_ALT;
        use crate::workbench_app::messages::impact::ImpactSnapshot;
        let text = "let a = foo + foo;\nlet b = foo;\n";
        let (mut state, dir) = temp_editor_state("mc-ctrl-d", text);
        let first_foo = text.find("foo").unwrap_or(0);
        state.controller.borrow_mut().place_cursor_at_byte(first_foo as u64, false);
        assert!(handle_platform_event(&mut state, &key_down(super::VK_J, MOD_CONTROL | MOD_SHIFT | MOD_ALT)));
        let before_sig = ImpactSnapshot::capture(&state).multicursor_sig;
        assert_eq!(state.shell.w6.multi_cursor_count, 3);

        // Ctrl+D duplicates all 3 inline `foo` selections and keeps 3 carets active.
        assert!(handle_platform_event(&mut state, &key_down(0x44, MOD_CONTROL)));
        let after_sig = ImpactSnapshot::capture(&state).multicursor_sig;
        assert_ne!(before_sig, after_sig);
        assert_eq!(state.shell.w6.multi_cursor_count, 3);
        let doc = state.controller.borrow().active_tab().and_then(|t| t.buffer().read_text().ok()).unwrap_or_default();
        assert_eq!(doc, "let a = foofoo + foofoo;\nlet b = foofoo;\n");

        // Single-step Undo restores original text and all 3 selections cleanly.
        assert!(handle_platform_event(&mut state, &key_down(0x5A, MOD_CONTROL)));
        let undone = state.controller.borrow().active_tab().and_then(|t| t.buffer().read_text().ok()).unwrap_or_default();
        assert_eq!(undone, text);
        assert_eq!(state.shell.w6.multi_cursor_count, 3);
        assert_eq!(state.shell.w6.editor_extra_selections.len(), 2);

        // Now test collapsed carets on two lines + Ctrl+D duplicates both lines.
        let proj = state.controller.borrow_mut().collapse_multicursor_mc().into_tuple();
        crate::workbench_app::input::editor::edit_entry::sync_mc_projection(&mut state, proj);
        state.controller.borrow_mut().place_cursor_at_byte(0, false);
        assert!(handle_platform_event(&mut state, &key_down(0x28, MOD_CONTROL | MOD_ALT)));
        assert_eq!(state.shell.w6.multi_cursor_count, 2);
        assert!(handle_platform_event(&mut state, &key_down(0x44, MOD_CONTROL)));
        let dup_lines = state.controller.borrow().active_tab().and_then(|t| t.buffer().read_text().ok()).unwrap_or_default();
        assert_eq!(dup_lines, "let a = foo + foo;\nlet a = foo + foo;\nlet b = foo;\nlet b = foo;\n");
        assert_eq!(state.shell.w6.multi_cursor_count, 2);
        assert!(handle_platform_event(&mut state, &key_down(0x5A, MOD_CONTROL)));
        let restored = state.controller.borrow().active_tab().and_then(|t| t.buffer().read_text().ok()).unwrap_or_default();
        assert_eq!(restored, text);
        assert_eq!(state.shell.w6.multi_cursor_count, 2);
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
