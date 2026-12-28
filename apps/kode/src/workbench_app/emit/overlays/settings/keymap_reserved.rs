// @author kongweiguang
#![deny(unsafe_code)]

//! Windows-reserved shortcut policy and localized conflict wording shared by Settings keymap UI.

use crate::workbench_app::i18n::tr_args;

/// Windows shell shortcuts that must never be assigned to editor actions.
const RESERVED_CHORDS: &[(&str, &str)] = &[
    ("alt+tab", "Windows"),
    ("alt+esc", "Windows"),
    ("alt+f4", "Windows"),
    ("alt+space", "Windows"),
    ("ctrl+alt+del", "Windows"),
    ("ctrl+shift+esc", "Windows"),
    ("ctrl+esc", "Windows"),
];

/// Returns a stable non-localized name for one reserved chord, if the chord is OS-owned.
///
/// The `Meta` modifier maps to the Windows key on Win32 input, so every `Meta` chord is treated
/// as reserved instead of allowing a binding that the shell would intercept before Kode.
#[must_use]
pub(crate) fn reserved_chord_label(chord: &str) -> Option<&'static str> {
    let normalized = chord.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    if normalized.starts_with("meta+") || normalized == "meta" {
        return Some("Windows");
    }
    RESERVED_CHORDS
        .iter()
        .find_map(|(candidate, label)| (*candidate == normalized).then_some(*label))
}

/// Formats the shared localized conflict message for one command or reserved shortcut name.
#[must_use]
pub(crate) fn conflict_warning(other: &str) -> String {
    tr_args(
        "settings-key-conflict",
        &[("other", kode_core::i18n::ArgValue::Str(other))],
    )
}

/// Short human-readable list shown in the recorder modal for OS-reserved shortcuts.
#[must_use]
pub(crate) const fn reserved_chord_hint() -> &'static str {
    "Win+… · Alt+Tab · Alt+F4 · Ctrl+Alt+Del"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_chords_cover_windows_meta_and_shell_switches() {
        assert_eq!(reserved_chord_label("Meta+L"), Some("Windows"));
        assert_eq!(reserved_chord_label("Alt+Tab"), Some("Windows"));
        assert_eq!(reserved_chord_label("Ctrl+Alt+Del"), Some("Windows"));
        assert_eq!(reserved_chord_label("Ctrl+Shift+N"), None);
        assert_eq!(reserved_chord_label("Ctrl+Alt+P"), None);
    }

    #[test]
    fn conflict_warning_uses_localized_template() {
        let warning = conflict_warning("Windows");
        assert!(warning.contains("Windows"));
    }
}
