// @author kongweiguang
#![deny(unsafe_code)]

//! Text-input routing for overlays and active text sinks.

use super::{InputTarget, overlay, resolve_input_target, resolve_without_overlay};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use kpui::platform::PlatformEvent;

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

pub(super) fn handle_text_input(state: &mut WorkbenchState, text: &str, from_ime: bool) -> bool {
    if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
        && super::super::filter::is_suppressed_chord_text(text, suppressed)
    {
        return true;
    }
    if super::super::filter::is_single_control_char(text) {
        return false;
    }
    if super::super::has_pending_close(state) {
        return false;
    }
    if state.shell.w6.git_log_refs_filter_focused {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if !filtered.is_empty() {
            state.shell.w6.git_log_refs_filter.push_str(&filtered);
        }
        return true;
    }
    let target = match resolve_input_target(state) {
        InputTarget::ImeComposition => resolve_without_overlay(state),
        other => other,
    };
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
}
