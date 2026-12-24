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
