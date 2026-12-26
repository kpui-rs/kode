// @author kongweiguang
#![deny(unsafe_code)]

//! Context-aware `KeymapEngine` with layered resolution (`Preset -> Plugin -> User`),
//! 2-step Chord buffer (`1500ms` timeout), static conflict detection, and importers.

mod conflict_report;
mod fuzzy;
mod persistence;
mod presets;

#[cfg(test)]
mod tests;

use core::fmt;

use crate::commands::{WhenContext, WhenExpr, when_may_overlap};

pub use conflict_report::{detect_keymap_conflicts, switch_keymap_preset};

pub use fuzzy::{
    BONUS_BASENAME_EXACT, BONUS_OPEN_TAB, BONUS_RECENCY_MAX, BONUS_WORD_BOUNDARY, FuzzyCandidate,
    FuzzyScoreInput, PENALTY_PER_DEPTH, fuzzy_match_score, rank_fuzzy_candidates,
};
pub use persistence::{
    ImportReport, ImportWarning, UserBindingDelta, UserKeymapConfig, bindings_to_deltas,
    import_jetbrains_json, import_jetbrains_xml, import_vscode_keybindings_json,
};
pub use presets::{eclipse_preset, intellij_idea_preset, preset_bindings, vscode_preset};

/// Default timeout window waiting for the second stroke of a 2-step key chord (`1,500 ms`).
pub const CHORD_TIMEOUT_MS: u64 = 1_500;

/// Bitmask modifier flags normalized across platforms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeyModifiers(u8);

impl KeyModifiers {
    pub const NONE: Self = Self(0);
    pub const CTRL: Self = Self(1 << 0);
    pub const SHIFT: Self = Self(1 << 1);
    pub const ALT: Self = Self(1 << 2);
    pub const META: Self = Self(1 << 3);

    /// Combines two modifier masks.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns whether `other` flags are all active inside `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Raw bitmask representation.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Platform-independent keystroke parsed from preset tables, configs, and input adapters.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyStroke {
    pub modifiers: KeyModifiers,
    pub key: String,
    pub double_tap: bool,
}

impl KeyStroke {
    /// Parses canonical strings like `"Ctrl+Shift+N"`, `"Alt+F12"`, or `"Double Shift"`.
    #[must_use]
    pub fn parse(spec: &str) -> Option<Self> {
        let trimmed = spec.trim();
        if trimmed.eq_ignore_ascii_case("double shift") {
            return Some(Self {
                modifiers: KeyModifiers::NONE,
                key: "Shift".to_owned(),
                double_tap: true,
            });
        }
        let mut mods = KeyModifiers::NONE;
        let mut key_part = None;
        for part in trimmed.split('+') {
            let tok = part.trim();
            if tok.is_empty() {
                // Handle literal "+" key like "Ctrl++".
                key_part = Some("+");
                continue;
            }
            if tok.eq_ignore_ascii_case("ctrl") || tok.eq_ignore_ascii_case("control") {
                mods = mods.union(KeyModifiers::CTRL);
            } else if tok.eq_ignore_ascii_case("shift") {
                mods = mods.union(KeyModifiers::SHIFT);
            } else if tok.eq_ignore_ascii_case("alt") || tok.eq_ignore_ascii_case("option") {
                mods = mods.union(KeyModifiers::ALT);
            } else if tok.eq_ignore_ascii_case("meta")
                || tok.eq_ignore_ascii_case("cmd")
                || tok.eq_ignore_ascii_case("win")
            {
                mods = mods.union(KeyModifiers::META);
            } else {
                key_part = Some(tok);
            }
        }
        let raw_key = key_part?;
        Some(Self {
            modifiers: mods,
            key: normalize_key_name(raw_key),
            double_tap: false,
        })
    }

    /// Formats this stroke in canonical human-readable notation (e.g. `Ctrl+Shift+N`).
    #[must_use]
    pub fn format_display(&self) -> String {
        if self.double_tap {
            return format!("Double {}", self.key);
        }
        let mut parts = Vec::with_capacity(5);
        if self.modifiers.contains(KeyModifiers::CTRL) {
            parts.push("Ctrl");
        }
        if self.modifiers.contains(KeyModifiers::ALT) {
            parts.push("Alt");
        }
        if self.modifiers.contains(KeyModifiers::SHIFT) {
            parts.push("Shift");
        }
        if self.modifiers.contains(KeyModifiers::META) {
            parts.push("Meta");
        }
        parts.push(&self.key);
        parts.join("+")
    }
}

impl fmt::Display for KeyStroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_display())
    }
}

/// Parses a single stroke or 2-step space-separated chord (e.g. `"Ctrl+K Ctrl+S"`).
#[must_use]
pub fn parse_chord(spec: &str) -> Option<Vec<KeyStroke>> {
    let trimmed = spec.trim();
    if trimmed.eq_ignore_ascii_case("double shift") {
        return KeyStroke::parse(trimmed).map(|s| vec![s]);
    }
    let mut strokes = Vec::with_capacity(2);
    for token in trimmed.split_whitespace() {
        strokes.push(KeyStroke::parse(token)?);
        if strokes.len() > 2 {
            return None;
        }
    }
    (!strokes.is_empty()).then_some(strokes)
}

/// Formats a 1- or 2-step chord canonically.
#[must_use]
pub fn format_chord(chord: &[KeyStroke]) -> String {
    chord
        .iter()
        .map(KeyStroke::format_display)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Provenance layer governing override priority (`User > Plugin > Preset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BindingSource {
    Preset = 0,
    Plugin = 1,
    User = 2,
}

/// Built-in keymap preset identifiers (`IntelliJIdea` is the sole default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeymapPresetId {
    #[default]
    IntelliJIdea,
    VsCode,
    Eclipse,
}

impl KeymapPresetId {
    /// Stable serialized preset identifier string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IntelliJIdea => "intellij-idea",
            Self::VsCode => "vscode",
            Self::Eclipse => "eclipse",
        }
    }

    /// Parses a preset identifier string (case-insensitive).
    #[must_use]
    pub fn from_str_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "intellij-idea" | "idea" | "intellij" => Some(Self::IntelliJIdea),
            "vscode" | "vs-code" | "code" => Some(Self::VsCode),
            "eclipse" => Some(Self::Eclipse),
            _ => None,
        }
    }
}

/// One resolved keybinding entry inside [`KeymapEngine`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub chord: Vec<KeyStroke>,
    pub action: String,
    pub when: Option<WhenExpr>,
    pub source: BindingSource,
    pub negated: bool,
}

/// Resolution outcome returned by [`KeymapEngine::resolve_stroke`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveOutcome<'a> {
    /// Exact chord + `WhenExpr` matched a live action.
    Matched(&'a str),
    /// First stroke of a 2-step chord matched; awaiting second stroke within `CHORD_TIMEOUT_MS`.
    PrefixPending,
    /// No active binding matched; caller should forward stroke to editor/text input.
    Unmatched,
}

/// Static conflict descriptor reported when two bindings share a chord and overlapping `WhenExpr`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapConflict {
    pub chord: String,
    pub action_a: String,
    pub action_b: String,
    pub when_a: Option<String>,
    pub when_b: Option<String>,
}

/// Layered, context-aware keymap resolver with 2-step chord buffering and conflict detection.
#[derive(Clone, Debug)]
pub struct KeymapEngine {
    preset: KeymapPresetId,
    bindings: Vec<KeyBinding>,
    pending_first: Option<(KeyStroke, u64)>,
}

impl Default for KeymapEngine {
    fn default() -> Self {
        Self::with_preset(KeymapPresetId::default())
    }
}

impl KeymapEngine {
    /// Builds a new engine loaded with `preset` (`IntelliJIdea` is the sole default).
    #[must_use]
    pub fn with_preset(preset: KeymapPresetId) -> Self {
        Self {
            preset,
            bindings: preset_bindings(preset),
            pending_first: None,
        }
    }

    /// Returns the active built-in preset identifier.
    #[must_use]
    pub const fn preset(&self) -> KeymapPresetId {
        self.preset
    }

    /// Returns all registered bindings across layers.
    #[must_use]
    pub fn bindings(&self) -> &[KeyBinding] {
        &self.bindings
    }

    /// Switches preset, optionally preserving existing user/plugin layer overrides.
    pub fn switch_preset(&mut self, next: KeymapPresetId, keep_user_overrides: bool) {
        let kept: Vec<KeyBinding> = if keep_user_overrides {
            self.bindings
                .iter()
                .filter(|b| b.source != BindingSource::Preset)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        self.preset = next;
        self.bindings = preset_bindings(next);
        self.bindings.extend(kept);
        self.pending_first = None;
    }

    /// Appends one plugin or user binding override (or negation rule).
    pub fn push_override(&mut self, binding: KeyBinding) {
        self.bindings.push(binding);
    }

    /// Clears any in-progress 2-step chord prefix.
    pub fn reset_chord(&mut self) {
        self.pending_first = None;
    }

    /// Resolves a single incoming `stroke` at `now_ms`, managing the `1500ms` chord buffer.
    pub fn resolve_stroke<'a>(
        &'a mut self,
        stroke: &KeyStroke,
        now_ms: u64,
        ctx: &WhenContext<'_>,
    ) -> ResolveOutcome<'a> {
        if let Some((first, started_at)) = self.pending_first.take()
            && now_ms.saturating_sub(started_at) <= CHORD_TIMEOUT_MS
            && let Some(idx) = self.match_chord_index(&[first, stroke.clone()], ctx)
        {
            return ResolveOutcome::Matched(&self.bindings[idx].action);
        }
        if let Some(idx) = self.match_chord_index(core::slice::from_ref(stroke), ctx) {
            return ResolveOutcome::Matched(&self.bindings[idx].action);
        }
        if self.has_chord_prefix(stroke, ctx) {
            self.pending_first = Some((stroke.clone(), now_ms));
            return ResolveOutcome::PrefixPending;
        }
        ResolveOutcome::Unmatched
    }

    /// Zero-allocation lookup of the highest-precedence active binding for `chord` under `ctx`.
    #[must_use]
    pub fn match_chord_slice<'a>(
        &'a self,
        chord: &[KeyStroke],
        ctx: &WhenContext<'_>,
    ) -> Option<&'a str> {
        self.match_chord_index(chord, ctx)
            .map(|idx| self.bindings[idx].action.as_str())
    }

    fn match_chord_index(&self, chord: &[KeyStroke], ctx: &WhenContext<'_>) -> Option<usize> {
        // Iterate highest layer first (User -> Plugin -> Preset), newest override winning.
        for layer in [BindingSource::User, BindingSource::Plugin, BindingSource::Preset] {
            for (idx, binding) in self.bindings.iter().enumerate().rev() {
                if binding.source != layer || binding.chord.as_slice() != chord {
                    continue;
                }
                let when_ok = binding.when.as_ref().is_none_or(|expr| expr.eval(ctx));
                if !when_ok {
                    continue;
                }
                if binding.negated {
                    // Explicit negation suppresses lower-layer bindings matching this chord+action.
                    return None;
                }
                return Some(idx);
            }
        }
        None
    }

    /// Detects static conflicts where two live bindings share the same chord and overlapping `WhenExpr`.
    #[must_use]
    pub fn detect_conflicts(&self) -> Vec<KeymapConflict> {
        let active: Vec<&KeyBinding> = self.bindings.iter().filter(|b| !b.negated).collect();
        let mut conflicts = Vec::new();
        for i in 0..active.len() {
            for j in (i + 1)..active.len() {
                let a = active[i];
                let b = active[j];
                if a.chord != b.chord || a.action == b.action {
                    continue;
                }
                if a.source != b.source {
                    continue;
                }
                if when_may_overlap(a.when.as_ref(), b.when.as_ref()) {
                    conflicts.push(KeymapConflict {
                        chord: format_chord(&a.chord),
                        action_a: a.action.clone(),
                        action_b: b.action.clone(),
                        when_a: a.when.as_ref().map(WhenExpr::format_canonical),
                        when_b: b.when.as_ref().map(WhenExpr::format_canonical),
                    });
                }
            }
        }
        conflicts
    }

    fn has_chord_prefix(&self, first: &KeyStroke, ctx: &WhenContext<'_>) -> bool {
        self.bindings.iter().any(|b| {
            !b.negated
                && b.chord.len() == 2
                && b.chord.first() == Some(first)
                && b.when.as_ref().is_none_or(|expr| expr.eval(ctx))
        })
    }
}

fn normalize_key_name(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "esc" | "escape" => "Esc".to_owned(),
        "enter" | "return" => "Enter".to_owned(),
        "space" | "spacebar" => "Space".to_owned(),
        "backspace" | "back" => "Backspace".to_owned(),
        "delete" | "del" => "Delete".to_owned(),
        "tab" => "Tab".to_owned(),
        "up" => "Up".to_owned(),
        "down" => "Down".to_owned(),
        "left" => "Left".to_owned(),
        "right" => "Right".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other if other.starts_with('f') && other[1..].bytes().all(|b| b.is_ascii_digit()) => {
            other.to_ascii_uppercase()
        }
        _ => raw.to_owned(),
    }
}
