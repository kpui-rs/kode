// @author kongweiguang
#![deny(unsafe_code)]

//! Text-input routing for overlays and active text sinks.

use super::{InputTarget, overlay, resolve_input_target, resolve_without_overlay};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use kpui::platform::PlatformEvent;

#[path = "commit_key.rs"]
mod commit_key;
pub(super) use self::commit_key::handle_commit_key;

/// Tracks held modifier keys from `KeyInput` edges so `TextInput` and synthetic `PostMessage`
/// chords respect `Ctrl`/`Alt`/`Meta`/`Shift` even when OS `GetKeyState` is unupdated.
pub(super) fn update_held_mods(state: &mut WorkbenchState, vk: u32, pressed: bool) {
    use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT};
    let bit = match vk {
        0x10 | 0xA0 | 0xA1 => MOD_SHIFT,
        0x11 | 0xA2 | 0xA3 => MOD_CONTROL,
        0x12 | 0xA4 | 0xA5 => MOD_ALT,
        0x5B | 0x5C => MOD_META,
        _ => return,
    };
    if pressed {
        state.shell.held_mods |= bit;
    } else {
        state.shell.held_mods &= !bit;
    }
}

/// Maps a Win32 virtual-key code to the lowercase ASCII character a companion `WM_CHAR` carries.
pub(super) const fn chord_char_for_vk(virtual_key: u32) -> Option<char> {
    match virtual_key {
        0x41..=0x5A => Some(((virtual_key - 0x41) as u8 + b'a') as char),
        0x30..=0x39 => Some(((virtual_key - 0x30) as u8 + b'0') as char),
        0x20 => Some(' '),
        0xBA => Some(';'),
        0xBB => Some('='),
        0xBC => Some(','),
        0xBD => Some('-'),
        0xBE => Some('.'),
        0xBF => Some('/'),
        0xC0 => Some('`'),
        0xDB => Some('['),
        0xDC => Some('\\'),
        0xDD => Some(']'),
        0xDE => Some('\''),
        _ => None,
    }
}

/// Arms companion `WM_CHAR` suppression whenever a `Ctrl`/`Alt`/`Meta` chord was consumed.
///
/// Leaving unhandled chords unarmed preserves `AltGr` (`Ctrl+Alt`) international character input,
/// while omitting plain `Shift` preserves uppercase typing.
pub(super) fn arm_chord_suppression(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
    handled: bool,
) {
    use super::{MOD_ALT, MOD_CONTROL, MOD_META};
    if handled
        && (exact_mods & (MOD_CONTROL | MOD_ALT | MOD_META)) != 0
        && state.shell.suppress_ctrl_char.is_none()
    {
        state.shell.suppress_ctrl_char = chord_char_for_vk(virtual_key);
    }
}

pub(super) fn handle_text_input(state: &mut WorkbenchState, text: &str, from_ime: bool) -> bool {
    if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
        && !from_ime
        && super::super::filter::is_suppressed_chord_text(text, suppressed)
    {
        return true;
    }
    // Any non-IME printable WM_CHAR arriving while Ctrl or Meta is held (excluding AltGr = Ctrl+Alt)
    // is a trailing shortcut artifact and must never leak into buffers or text inputs.
    if !from_ime
        && (state.shell.held_mods & (super::MOD_CONTROL | super::MOD_META)) != 0
        && (state.shell.held_mods & super::MOD_ALT) == 0
    {
        return true;
    }
    if super::super::filter::is_single_control_char(text) {
        return false;
    }
    if super::super::has_pending_close(state) {
        return false;
    }
    if super::super::git_log_keys::handle_git_log_modal_text(state, text)
        || super::super::git_log_keys::handle_git_log_filter_popover_text(state, text)
    {
        return true;
    }
    if super::super::overlay_dispatch::handle_git_log_tag_prompt_text(state, text) {
        return true;
    }
    let target = match resolve_input_target(state) {
        InputTarget::ImeComposition => resolve_without_overlay(state),
        other => other,
    };
    if state.shell.w6.git_log_refs_filter_focused
        && !matches!(target, InputTarget::Overlay(_))
    {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if !filtered.is_empty() {
            state.shell.w6.git_log_refs_filter.push_str(&filtered);
        }
        return true;
    }
    match target {
        InputTarget::Overlay(overlay) => overlay::route_overlay_text(state, overlay, text),
        InputTarget::Panel(PanelId::Project) => {
            if !state.shell.w6.explorer_filter_focused
                && (state.shell.held_mods & (super::MOD_CONTROL | super::MOD_ALT | super::MOD_META))
                    == 0
                && super::super::explorer_view::try_handle_speed_search_text(state, text)
                    .unwrap_or(false)
            {
                return true;
            }
            overlay::route_explorer_filter_text(state, text, from_ime)
        }
        InputTarget::TextSink(_) | InputTarget::Panel(_) | InputTarget::GlobalShortcut => {
            route_text_sink_text(state, text, from_ime)
        }
        InputTarget::ImeComposition => false,
    }
}

/// Routes text to the active text sink after overlays have been excluded.
fn route_text_sink_text(state: &mut WorkbenchState, text: &str, from_ime: bool) -> bool {
    let event = PlatformEvent::TextInput {
        window: state.window_id,
        text: text.to_string(),
        from_ime,
    };
    if let Some(handled) =
        super::super::explorer_filter::try_handle_explorer_filter_event(state, &event)
    {
        return handled;
    }
    if let Some(handled) = super::super::dialog_events::handle_w8_text(state, text) {
        return handled;
    }
    if let Some(handled) = super::super::editor::handle_aux_text_input(state, text) {
        return handled;
    }
    let diff = super::super::diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    let panel_vis = |p| state.shell.is_panel_effectively_visible(p, diff);
    match state.shell.active_input {
        ActiveInput::Terminal if panel_vis(PanelId::Terminal) => {
            super::super::pointer_terminal::handle_terminal_text_input(state, text)
        }
        ActiveInput::Search if panel_vis(PanelId::Search) => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return false;
            }
            state.shell.search_query.push_str(&filtered);
            super::super::filter::restart_search(state);
            true
        }
        ActiveInput::Commit if panel_vis(PanelId::Commit) => {
            let filtered = super::super::filter::normalize_multiline_text(text);
            if filtered.is_empty() {
                return false;
            }
            let _ = state.shell.commit_composer.push_text(&filtered, 0);
            state.shell.commit_message = state.shell.commit_composer.text().to_owned();
            state
                .amend_draft
                .mark_draft_edited(&state.shell.commit_message);
            true
        }
        ActiveInput::Editor if super::super::filter::editor_owns_input(state) => {
            let filtered = super::super::filter::normalize_multiline_text(text);
            if filtered.is_empty() {
                return false;
            }
            if let Some(handled) = super::super::vim::try_handle_vim_text(state, &filtered) {
                return handled;
            }
            super::super::editor::handle_editor_text_char(
                state,
                &filtered,
                state.ime_composing || from_ime,
            )
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::input::routing::handle_platform_input;
    use kpui::types::WindowId;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_state() -> (std::path::PathBuf, WorkbenchState) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-ss-mod-{}-{nonce}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("alpha.rs"), "fn alpha() {}\n");
        let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.activate_panel(PanelId::Project);
        state.shell.w6.explorer_tree_focused = true;
        (dir, state)
    }

    #[test]
    fn speed_search_ignores_text_while_ctrl_alt_or_meta_is_held_and_postmessage_chords_dispatch() {
        let (dir, mut state) = temp_state();
        // Text arriving while Ctrl/Alt/Meta is held must never activate Speed Search.
        for vk in [0x11_u32, 0x12, 0x5B] {
            handle_platform_input(
                &mut state,
                &PlatformEvent::KeyInput {
                    window: WindowId::INVALID,
                    virtual_key: vk,
                    pressed: true,
                    modifiers: 0,
                },
            );
            handle_platform_input(
                &mut state,
                &PlatformEvent::TextInput {
                    window: WindowId::INVALID,
                    text: "f".to_owned(),
                    from_ime: false,
                },
            );
            assert!(
                !state.controller.borrow().explorer_speed_search().is_active(),
                "vk=0x{vk:x} leaked into Speed Search"
            );
            handle_platform_input(
                &mut state,
                &PlatformEvent::KeyInput {
                    window: WindowId::INVALID,
                    virtual_key: vk,
                    pressed: false,
                    modifiers: 0,
                },
            );
        }
        // Synthetic PostMessage-style Ctrl+Shift+F (modifiers=0 on VK_F) must open Find in Files.
        for (vk, pressed) in [(0x11_u32, true), (0x10, true), (0x46, true), (0x46, false), (0x10, false), (0x11, false)] {
            handle_platform_input(
                &mut state,
                &PlatformEvent::KeyInput {
                    window: WindowId::INVALID,
                    virtual_key: vk,
                    pressed,
                    modifiers: 0,
                },
            );
        }
        assert!(state.shell.w6.find_in_files_open);
        assert!(!state.controller.borrow().explorer_speed_search().is_active());
        assert_eq!(state.shell.held_mods, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn send_chord_with_companion_char(
        state: &mut WorkbenchState,
        vk: u32,
        mods: u16,
        companion: &str,
    ) {
        assert!(handle_platform_input(
            state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: vk,
                pressed: true,
                modifiers: mods,
            },
        ));
        let _ = handle_platform_input(
            state,
            &PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: companion.to_owned(),
                from_ime: false,
            },
        );
        let _ = handle_platform_input(
            state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: vk,
                pressed: false,
                modifiers: mods,
            },
        );
    }

    fn editor_state(label: &str, content: &str) -> (std::path::PathBuf, WorkbenchState) {
        use crate::workbench_app::shell_state::ActiveInput;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-w10-{label}-{}-{nonce}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("lib.rs"), content);
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        wb.open_file("lib.rs").unwrap_or_else(|e| panic!("{e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        (dir, state)
    }

    #[test]
    fn shift_alt_f_and_ctrl_h_suppress_companion_char() {
        use crate::workbench_app::input::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};
        let src = "pub fn compute_value(a: i32) -> i32 {\n    let alpha = a;\n    alpha\n}\n";
        let (dir, mut state) = editor_state("chord-suppress", src);

        // Shift+Alt+F fires Format Document and must suppress companion 'f'/'F'.
        send_chord_with_companion_char(&mut state, 0x46, MOD_SHIFT | MOD_ALT, "f");
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), src);
        send_chord_with_companion_char(&mut state, 0x46, MOD_SHIFT | MOD_ALT, "F");
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), src);

        // Ctrl+F then typing query then Ctrl+H must not leak 'h' into the Replace input box.
        send_chord_with_companion_char(&mut state, 0x46, MOD_CONTROL, "f");
        assert!(state.shell.w6.find_replace.open);
        assert_eq!(state.shell.w6.find_replace.query, "");
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "alpha".to_owned(),
                from_ime: false,
            },
        ));
        send_chord_with_companion_char(&mut state, 0x48, MOD_CONTROL, "h");
        assert!(state.shell.w6.find_replace.replace_open);
        assert!(state.shell.w6.find_replace.focus_replace);
        assert_eq!(state.shell.w6.find_replace.replacement, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shift_f_altgr_and_ime_commit_type_cleanly() {
        use crate::workbench_app::input::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};
        let src = "pub fn compute_value(a: i32) -> i32 {\n    let alpha = a;\n    alpha\n}\n";
        let (dir, mut state) = editor_state("typing-preserved", src);

        // Normal Shift+F types uppercase 'F' cleanly.
        let _ = handle_platform_input(
            &mut state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x46,
                pressed: true,
                modifiers: MOD_SHIFT,
            },
        );
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "F".to_owned(),
                from_ime: false,
            },
        ));
        // Unhandled AltGr (Ctrl+Alt+Q) preserves '@' composition.
        let _ = handle_platform_input(
            &mut state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x51,
                pressed: true,
                modifiers: MOD_CONTROL | MOD_ALT,
            },
        );
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "@".to_owned(),
                from_ime: false,
            },
        ));
        // CJK IME commit arrives even right after a chord and is never swallowed.
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x46,
                pressed: true,
                modifiers: MOD_SHIFT | MOD_ALT,
            },
        ));
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "中文".to_owned(),
                from_ime: true,
            },
        ));
        let text = state.controller.borrow().active_buffer_text().unwrap_or_default();
        assert!(text.starts_with("F@中文"), "expected F@中文 prefix, got {text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_inserts_text_after_enter_and_ctrl_d_multicursor_edits_all_occurrences() {
        use crate::workbench_app::input::MOD_CONTROL;
        let src = "fn main() {\n    let alpha = 1;\n    let beta = alpha + alpha;\n}\n";
        let (dir, mut state) = editor_state("enter-mc", src);

        // Press Enter at offset 0 then insert a comment line via TextInput.
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x0D,
                pressed: true,
                modifiers: 0,
            },
        ));
        for ch in "// wave10_edit_marker".chars() {
            assert!(handle_platform_input(
                &mut state,
                &PlatformEvent::TextInput {
                    window: WindowId::INVALID,
                    text: ch.to_string(),
                    from_ime: false,
                },
            ));
        }
        let after_enter = state.controller.borrow().active_buffer_text().unwrap_or_default();
        assert!(
            after_enter.starts_with("\n// wave10_edit_markerfn main()"),
            "unexpected text after Enter + typing: {after_enter:?}"
        );

        // Position caret inside the first `alpha`, press Ctrl+D under VS Code preset, and replace all 3.
        state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
        let pos = after_enter.find("alpha").unwrap_or(0) as u64;
        state.controller.borrow_mut().place_cursor_at_byte(pos + 2, false);
        send_chord_with_companion_char(&mut state, 0x44, MOD_CONTROL, "d");
        send_chord_with_companion_char(&mut state, 0x44, MOD_CONTROL, "d");
        send_chord_with_companion_char(&mut state, 0x44, MOD_CONTROL, "d");
        assert!(state.shell.w6.multi_cursor_count >= 3);
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "gamma".to_owned(),
                from_ime: false,
            },
        ));
        let replaced = state.controller.borrow().active_buffer_text().unwrap_or_default();
        assert!(!replaced.contains("alpha"), "expected all alpha replaced: {replaced:?}");
        assert_eq!(replaced.matches("gamma").count(), 3, "got {replaced:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
