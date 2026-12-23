// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded normalized key conversion shared by the modal parser.

use kode_core::services::InputEvent;

use super::types::{VIM_MODIFIER_ALT, VIM_MODIFIER_CONTROL, VIM_MODIFIER_META, VIM_MODIFIER_SHIFT};

const MAX_KEY_BYTES: usize = 64;
pub(super) const MAX_COMMAND_LINE_BYTES: usize = 4_096;
const ALLOWED_MODIFIERS: u8 =
    VIM_MODIFIER_CONTROL | VIM_MODIFIER_ALT | VIM_MODIFIER_SHIFT | VIM_MODIFIER_META;

/// Holds the stable key spelling and its independently checked modifier state.
#[derive(Debug)]
pub(super) struct NormalizedStroke {
    pub(super) key: String,
    pub(super) spelling: String,
    pub(super) modifiers: u8,
}

/// Detects key names reserved for active input-method or dead-key composition.
pub(super) fn is_ime_event(key: &str) -> bool {
    let normalized = key.trim().to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "process"
            | "processkey"
            | "vk_processkey"
            | "imeprocess"
            | "composition"
            | "compose"
            | "convert"
            | "nonconvert"
            | "kanamode"
            | "hangulmode"
            | "kanjimode"
    ) || normalized.starts_with("ime")
        || normalized.starts_with("composition")
        || normalized.starts_with("dead")
}

/// Canonicalizes a normalized event and preserves the shared core modifier bit layout.
pub(super) fn normalize_event(event: &InputEvent) -> Option<NormalizedStroke> {
    if event.modifiers & !ALLOWED_MODIFIERS != 0 || event.key.len() > MAX_KEY_BYTES {
        return None;
    }
    let raw = event.key.trim();
    if raw.is_empty() {
        return None;
    }
    let mut modifiers = event.modifiers;
    let mut key = raw.to_ascii_lowercase();
    if raw.len() == 1 && raw.as_bytes()[0].is_ascii_uppercase() {
        modifiers |= VIM_MODIFIER_SHIFT;
    }
    key = match key.as_str() {
        "esc" | "escape" | "\u{1b}" => "escape".to_owned(),
        "return" | "enter" => "enter".to_owned(),
        " " | "space" => "space".to_owned(),
        "backspace" => "backspace".to_owned(),
        _ => key,
    };
    let spelling = super::types::canonical_stroke(&key, modifiers);
    Some(NormalizedStroke {
        key,
        spelling,
        modifiers,
    })
}

/// Converts one plain normalized key into text without consuming modified shortcuts.
pub(super) fn command_text(event: &InputEvent, stroke: &NormalizedStroke) -> Option<String> {
    if stroke.modifiers & (VIM_MODIFIER_CONTROL | VIM_MODIFIER_ALT | VIM_MODIFIER_META) != 0 {
        return None;
    }
    if stroke.key == "space" {
        return Some(" ".to_owned());
    }
    let mut chars = event.key.chars();
    let character = chars.next()?;
    if chars.next().is_some() || character.is_control() {
        return None;
    }
    let value = if stroke.modifiers & VIM_MODIFIER_SHIFT != 0 && character.is_ascii_lowercase() {
        character.to_ascii_uppercase()
    } else {
        character
    };
    Some(value.to_string())
}
