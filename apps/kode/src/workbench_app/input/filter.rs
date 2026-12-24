// @author kongweiguang

//! Control-character suppression and multiline text normalization for keyboard routing.

/// Returns whether `text` is the translated ASCII char or control byte of a Ctrl chord.
pub(super) fn is_suppressed_chord_text(text: &str, chord_char: char) -> bool {
    let mut chars = text.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    if chars.next().is_some() {
        return false;
    }
    if ch.eq_ignore_ascii_case(&chord_char) {
        return true;
    }
    let ctrl_byte = chord_char.to_ascii_lowercase() as u8;
    ctrl_byte.is_ascii_lowercase() && (ch as u32) == u32::from(ctrl_byte - b'a' + 1)
}

/// Identifies translated single control-character `WM_CHAR` events owned by `KeyInput`.
pub(super) fn is_single_control_char(text: &str) -> bool {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => ch.is_control(),
        _ => false,
    }
}

/// Normalizes CRLF/CR to LF and preserves tabs while stripping disallowed control bytes.
pub(super) fn normalize_multiline_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
        .collect()
}

/// Polls background Explorer, Search, Terminal, and LSP completions on idle/wake events.
pub(super) fn handle_async_wake(state: &mut super::WorkbenchState) -> bool {
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let had_error = controller.oldest_service_error().is_some();
    let (explorer_applied, search_applied) = controller.poll_services();
    let has_error = controller.oldest_service_error().is_some();
    explorer_applied > 0 || search_applied > 0 || (!had_error && has_error)
}

/// Handles Backspace inside the Settings sidebar live search input when focused.
pub(super) fn handle_settings_search_key(state: &mut super::WorkbenchState, vk: u32) -> bool {
    if state.shell.settings_open && state.shell.settings.search_focused && vk == 0x08 {
        return state.shell.settings.search_query.pop().is_some();
    }
    false
}

/// Appends single-line text into the Settings sidebar live search input when focused.
pub(super) fn handle_settings_search_text(state: &mut super::WorkbenchState, text: &str) -> bool {
    if !state.shell.settings_open || !state.shell.settings.search_focused {
        return false;
    }
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    state.shell.settings.search_query.push_str(&filtered);
    true
}
