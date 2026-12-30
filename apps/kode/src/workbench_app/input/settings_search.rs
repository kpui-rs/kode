// @author kongweiguang
#![deny(unsafe_code)]

//! Live keyboard handling for the Settings sidebar search input (typing, Backspace, Ctrl+A).

use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, WorkbenchState};

const VK_BACK: u32 = 0x08;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_A: u32 = 0x41;

/// Handles Backspace, `Ctrl+A`, and selection-resetting navigation inside the Settings search box.
///
/// Uses `suppress_ctrl_char` so the trailing `TextInput("a")` emitted by some hosts after
/// `Ctrl+A` never overwrites the freshly selected query.
pub(super) fn handle_settings_search_key(
    state: &mut WorkbenchState,
    vk: u32,
    modifiers: u16,
) -> bool {
    if !state.shell.settings_open || !state.shell.settings.search_focused {
        return false;
    }
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if vk == VK_A && exact == MOD_CONTROL {
        state.shell.suppress_ctrl_char = Some('a');
        state.shell.settings.search_select_all = !state.shell.settings.search_query.is_empty();
        return true;
    }
    if vk == VK_BACK {
        if state.shell.settings.search_select_all {
            state.shell.settings.search_select_all = false;
            return !std::mem::take(&mut state.shell.settings.search_query).is_empty();
        }
        return state.shell.settings.search_query.pop().is_some();
    }
    if matches!(vk, VK_LEFT | VK_RIGHT) && state.shell.settings.search_select_all {
        state.shell.settings.search_select_all = false;
        return true;
    }
    false
}

/// Appends single-line text into the Settings search input, replacing all text after `Ctrl+A`.
pub(super) fn handle_settings_search_text(state: &mut WorkbenchState, text: &str) -> bool {
    if !state.shell.settings_open || !state.shell.settings.search_focused {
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
    if state.shell.settings.search_select_all {
        state.shell.settings.search_query.clear();
        state.shell.settings.search_select_all = false;
    }
    state.shell.settings.search_query.push_str(&filtered);
    true
}
