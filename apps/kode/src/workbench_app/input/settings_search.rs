// @author kongweiguang
#![deny(unsafe_code)]

//! Live keyboard handling for Settings sidebar search and Keymap inline filter inputs.

use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, WorkbenchState};

const VK_BACK: u32 = 0x08;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_A: u32 = 0x41;

/// Handles Backspace, `Ctrl+A`, and selection-resetting navigation for the active Settings box.
///
/// Uses `suppress_ctrl_char` so the trailing `TextInput("a")` emitted by some hosts after
/// `Ctrl+A` never overwrites the freshly selected query.
pub(super) fn handle_settings_search_key(
    state: &mut WorkbenchState,
    vk: u32,
    modifiers: u16,
) -> bool {
    if !state.shell.settings_open {
        return false;
    }
    let use_keymap = state.shell.settings.keymap_filter.focused;
    if !use_keymap && !state.shell.settings.search_focused {
        return false;
    }
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    let (query, select_all) = if use_keymap {
        (
            &mut state.shell.settings.keymap_filter.query,
            &mut state.shell.settings.keymap_filter.select_all,
        )
    } else {
        (
            &mut state.shell.settings.search_query,
            &mut state.shell.settings.search_select_all,
        )
    };
    if vk == VK_A && exact == MOD_CONTROL {
        state.shell.suppress_ctrl_char = Some('a');
        *select_all = !query.is_empty();
        return true;
    }
    if vk == VK_BACK {
        let changed = if *select_all {
            *select_all = false;
            !std::mem::take(query).is_empty()
        } else {
            query.pop().is_some()
        };
        if changed && use_keymap {
            state.shell.w6.settings_body_scroll = 0;
        }
        return changed;
    }
    if matches!(vk, VK_LEFT | VK_RIGHT) && *select_all {
        *select_all = false;
        return true;
    }
    false
}

/// Appends single-line text into the active Settings search or Keymap filter input.
pub(super) fn handle_settings_search_text(state: &mut WorkbenchState, text: &str) -> bool {
    if !state.shell.settings_open {
        return false;
    }
    let use_keymap = state.shell.settings.keymap_filter.focused;
    if !use_keymap && !state.shell.settings.search_focused {
        return false;
    }
    if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
        && super::filter::is_suppressed_chord_text(text, suppressed)
    {
        return true;
    }
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    let (query, select_all) = if use_keymap {
        (
            &mut state.shell.settings.keymap_filter.query,
            &mut state.shell.settings.keymap_filter.select_all,
        )
    } else {
        (
            &mut state.shell.settings.search_query,
            &mut state.shell.settings.search_select_all,
        )
    };
    if *select_all {
        query.clear();
        *select_all = false;
    }
    query.push_str(&filtered);
    if use_keymap {
        state.shell.w6.settings_body_scroll = 0;
    }
    true
}
