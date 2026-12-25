// @author kongweiguang
#![deny(unsafe_code)]

//! Configurable `vim.handleKeys` arbitration between Vim bindings and IDE shortcuts.

use std::collections::BTreeMap;

use kode_core::services::InputEvent;

use super::types::{
    VIM_MODIFIER_ALT, VIM_MODIFIER_CONTROL, VIM_MODIFIER_META, VIM_MODIFIER_SHIFT, VimMode,
};

/// Arbitration table deciding whether Vim or the IDE owns modified shortcuts (`Ctrl+...`).
///
/// Defaults intentionally reserve common workbench chords (`Ctrl+Shift+N`, `Ctrl+Shift+A`,
/// `Ctrl+Alt+S`, `Ctrl+S`, `Ctrl+E`, `Ctrl+Tab`, `Ctrl+F`) for the IDE while granting
/// navigation/redo/visual-block chords (`Ctrl+D`, `Ctrl+U`, `Ctrl+R`, `Ctrl+B`, `Ctrl+V`)
/// to Vim in modal modes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VimHandleKeys {
    entries: BTreeMap<String, bool>,
}

impl Default for VimHandleKeys {
    fn default() -> Self {
        let mut entries = BTreeMap::new();
        for ide_chord in [
            "<C-S-n>",
            "<C-S-a>",
            "<C-A-s>",
            "<C-s>",
            "<C-e>",
            "<C-Tab>",
            "<C-f>",
        ] {
            entries.insert(ide_chord.to_owned(), false);
        }
        for vim_chord in ["<C-d>", "<C-u>", "<C-r>", "<C-b>", "<C-v>"] {
            entries.insert(vim_chord.to_owned(), true);
        }
        Self { entries }
    }
}

impl VimHandleKeys {
    /// Overrides whether Vim consumes one chord (e.g. `set("<C-s>", true)`).
    pub fn set(&mut self, chord: &str, vim_handles: bool) {
        self.entries.insert(normalize_chord(chord), vim_handles);
    }

    /// Returns the configured ownership rule for a chord, if explicitly listed.
    #[must_use]
    pub fn get(&self, chord: &str) -> Option<bool> {
        self.entries.get(&normalize_chord(chord)).copied()
    }

    /// Decides whether Vim should intercept `event` in `mode` before the IDE keymap.
    #[must_use]
    pub fn should_vim_handle(&self, mode: VimMode, event: &InputEvent) -> bool {
        let has_ctrl = event.modifiers & VIM_MODIFIER_CONTROL != 0;
        let has_alt = event.modifiers & VIM_MODIFIER_ALT != 0;
        let has_meta = event.modifiers & VIM_MODIFIER_META != 0;
        // Always let Vim handle Escape / Ctrl+[ to exit Insert or cancel pending operators.
        let lower = event.key.trim().to_ascii_lowercase();
        if matches!(lower.as_str(), "esc" | "escape" | "\u{1b}")
            || (has_ctrl && !has_alt && !has_meta && lower == "[")
        {
            return true;
        }
        // In Insert mode, leave modified chords to the IDE so Ctrl+S / Ctrl+V / Ctrl+Space work.
        if mode == VimMode::Insert {
            return false;
        }
        if has_meta {
            return false;
        }
        if has_ctrl {
            if let Some(chord) = format_event_chord(event)
                && let Some(handled) = self.entries.get(&chord)
            {
                return *handled;
            }
            // Unlisted Ctrl+Shift / Ctrl+Alt chords default to IDE so workbench shortcuts stay reachable.
            let has_shift = event.modifiers & VIM_MODIFIER_SHIFT != 0;
            if has_shift || has_alt {
                return false;
            }
            return true;
        }
        if has_alt {
            return false;
        }
        true
    }
}

/// Formats a normalized `InputEvent` into canonical `<C-...>` notation.
#[must_use]
pub fn format_event_chord(event: &InputEvent) -> Option<String> {
    let raw = event.key.trim();
    if raw.is_empty() {
        return None;
    }
    let mut mods = event.modifiers;
    if raw.len() == 1 && raw.as_bytes()[0].is_ascii_uppercase() {
        mods |= VIM_MODIFIER_SHIFT;
    }
    let key = match raw.to_ascii_lowercase().as_str() {
        "tab" => "Tab".to_owned(),
        "esc" | "escape" => "Esc".to_owned(),
        "enter" | "return" => "CR".to_owned(),
        "space" | " " => "Space".to_owned(),
        other => other.to_owned(),
    };
    let mut out = String::from('<');
    if mods & VIM_MODIFIER_CONTROL != 0 {
        out.push_str("C-");
    }
    if mods & VIM_MODIFIER_ALT != 0 {
        out.push_str("A-");
    }
    if mods & VIM_MODIFIER_SHIFT != 0 {
        out.push_str("S-");
    }
    out.push_str(&key);
    out.push('>');
    Some(out)
}

/// Canonicalizes case differences in `<C-S-n>` / `<c-s-N>` chord keys.
fn normalize_chord(chord: &str) -> String {
    let trimmed = chord.trim();
    let Some(inner) = trimmed.strip_prefix('<').and_then(|s| s.strip_suffix('>')) else {
        return trimmed.to_owned();
    };
    let parts: Vec<&str> = inner.split('-').collect();
    if parts.is_empty() {
        return trimmed.to_owned();
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    for &part in &parts[..parts.len() - 1] {
        match part.to_ascii_uppercase().as_str() {
            "C" | "CTRL" => ctrl = true,
            "A" | "ALT" => alt = true,
            "S" | "SHIFT" => shift = true,
            _ => {}
        }
    }
    let last = parts[parts.len() - 1];
    let key = match last.to_ascii_lowercase().as_str() {
        "tab" => "Tab".to_owned(),
        "esc" | "escape" => "Esc".to_owned(),
        "cr" | "enter" | "return" => "CR".to_owned(),
        "space" => "Space".to_owned(),
        other => other.to_owned(),
    };
    let mut out = String::from('<');
    if ctrl {
        out.push_str("C-");
    }
    if alt {
        out.push_str("A-");
    }
    if shift {
        out.push_str("S-");
    }
    out.push_str(&key);
    out.push('>');
    out
}
