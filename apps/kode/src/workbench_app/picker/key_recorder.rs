// @author kongweiguang
#![deny(unsafe_code)]

//! Live `KeyChordRecorder` state, 3-preset enum (`IntelliJ IDEA` default), and `keymap.json` I/O.

#![cfg_attr(not(test), allow(dead_code, reason = "KeyChordRecorder state and keymap.json I/O shared by Settings and unit tests."))]

use std::path::Path;

/// Two-step chord wait timeout in milliseconds (`kode/10` section 3).
pub(crate) const CHORD_TIMEOUT_MS: u64 = 1_500;
pub(crate) use crate::workbench_app::chrome::tokens::RECORDER_MODAL_W_PX;

/// Built-in keymap presets (`IntelliJ IDEA` is the unique default preset).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum KeymapPreset {
    #[default]
    IntelliJIdea,
    VsCode,
    Eclipse,
}

impl KeymapPreset {
    /// All presets in selector display order.
    pub(crate) const ALL: [Self; 3] = [Self::IntelliJIdea, Self::VsCode, Self::Eclipse];

    /// Stable serialized preset identifier persisted in `keymap.json`.
    #[must_use]
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::IntelliJIdea => "intellij-idea",
            Self::VsCode => "vscode",
            Self::Eclipse => "eclipse",
        }
    }

    /// Parses a preset identifier, defaulting safely to `IntelliJIdea`.
    #[must_use]
    pub(crate) fn from_id(raw: &str) -> Self {
        match raw.trim() {
            "vscode" => Self::VsCode,
            "eclipse" => Self::Eclipse,
            _ => Self::IntelliJIdea,
        }
    }

    /// Display name shown in the `Keys` settings preset dropdown.
    #[must_use]
    pub(crate) fn label(self) -> String {
        match self {
            Self::IntelliJIdea => crate::workbench_app::i18n::tr("common-keymap-preset-default"),
            Self::VsCode => "VS Code".to_owned(),
            Self::Eclipse => "Eclipse".to_owned(),
        }
    }
}

/// User choice when switching keymap presets with existing overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresetSwitchDecision {
    KeepOverrides,
    ResetOverrides,
}

/// One user-recorded keybinding override stored in `keymap.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecordedBinding {
    pub(crate) action_id: String,
    pub(crate) chord: String,
    pub(crate) when: String,
}

/// Persisted incremental user keymap file (`preset` + delta overrides).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UserKeymapFile {
    pub(crate) preset: KeymapPreset,
    pub(crate) overrides: Vec<RecordedBinding>,
}

impl UserKeymapFile {
    /// Switches preset applying the user's choice for existing overrides.
    pub(crate) fn switch_preset(&mut self, next: KeymapPreset, decision: PresetSwitchDecision) {
        self.preset = next;
        if decision == PresetSwitchDecision::ResetOverrides {
            self.overrides.clear();
        }
    }

    /// Inserts or replaces an override entry for `binding.action_id`.
    pub(crate) fn upsert_override(&mut self, binding: RecordedBinding) {
        if let Some(existing) = self
            .overrides
            .iter_mut()
            .find(|b| b.action_id == binding.action_id)
        {
            *existing = binding;
        } else {
            self.overrides.push(binding);
        }
    }

    /// Serializes `UserKeymapFile` to deterministic JSON with zero external crates.
    #[must_use]
    pub(crate) fn to_json(&self) -> String {
        let mut out = format!("{{\n  \"preset\": \"{}\",\n  \"bindings\": [", self.preset.id());
        for (i, b) in self.overrides.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "\n    {{\"action\":\"{}\",\"chord\":\"{}\",\"when\":\"{}\"}}",
                escape_json(&b.action_id),
                escape_json(&b.chord),
                escape_json(&b.when)
            ));
        }
        if !self.overrides.is_empty() {
            out.push('\n');
            out.push_str("  ");
        }
        out.push_str("]\n}\n");
        out
    }

    /// Parses a `keymap.json` payload, falling back cleanly on malformed entries.
    #[must_use]
    pub(crate) fn from_json(raw: &str) -> Self {
        let mut preset = KeymapPreset::default();
        if let Some(val) = extract_json_str(raw, "\"preset\"") {
            preset = KeymapPreset::from_id(val);
        }
        let mut overrides = Vec::new();
        for chunk in raw.split('{').skip(2) {
            let Some(obj) = chunk.split('}').next() else {
                continue;
            };
            let (Some(action), Some(chord)) = (
                extract_json_str(obj, "\"action\""),
                extract_json_str(obj, "\"chord\""),
            ) else {
                continue;
            };
            let when = extract_json_str(obj, "\"when\"").unwrap_or("");
            overrides.push(RecordedBinding {
                action_id: unescape_json(action),
                chord: unescape_json(chord),
                when: unescape_json(when),
            });
        }
        Self { preset, overrides }
    }

    /// Atomically persists `keymap.json` via sibling temp file + rename.
    pub(crate) fn save_atomic(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, self.to_json()).map_err(|e| format!("write temp failed: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("rename keymap failed: {e}")
        })
    }

    /// Loads `keymap.json` if present, defaulting to `IntelliJIdea` with no overrides.
    #[must_use]
    pub(crate) fn load_or_default(path: &Path) -> Self {
        std::fs::read_to_string(path).map_or_else(|_| Self::default(), |s| Self::from_json(&s))
    }
}

/// Interactive state for the centered `380px` `KeyChordRecorder` modal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyChordRecorderState {
    pub(crate) active: bool,
    pub(crate) action_id: String,
    pub(crate) strokes: Vec<String>,
    pub(crate) conflict_warning: Option<String>,
}

impl KeyChordRecorderState {
    /// Enters capture mode for `action_id`, bypassing ordinary global keymap resolution.
    pub(crate) fn begin(&mut self, action_id: String, current_chord: String) {
        self.active = true;
        self.action_id = action_id;
        self.strokes = if current_chord.is_empty() {
            Vec::new()
        } else {
            current_chord
                .split(' ')
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        };
        self.conflict_warning = None;
    }

    /// Captures one keystroke (max 2-step chord) and updates conflict detection.
    pub(crate) fn capture_stroke(
        &mut self,
        stroke: String,
        existing: &[RecordedBinding],
        when: &str,
    ) {
        if !self.active || stroke.trim().is_empty() {
            return;
        }
        if self.strokes.len() >= 2 {
            self.strokes.clear();
        }
        self.strokes.push(stroke);
        let candidate = self.chord_string();
        self.conflict_warning =
            detect_binding_conflict(&candidate, when, &self.action_id, existing).map(|other| {
                crate::workbench_app::i18n::tr_args(
                    "settings-key-conflict",
                    &[("other", kode_core::i18n::ArgValue::Str(other))],
                )
            });
    }

    /// Formats the recorded 1- or 2-step chord string.
    #[must_use]
    pub(crate) fn chord_string(&self) -> String {
        self.strokes.join(" ")
    }

    /// Confirms capture and returns a `RecordedBinding` ready for `keymap.json`.
    pub(crate) fn confirm(&mut self, when: &str) -> Option<RecordedBinding> {
        if !self.active || self.strokes.is_empty() {
            return None;
        }
        self.active = false;
        Some(RecordedBinding {
            action_id: std::mem::take(&mut self.action_id),
            chord: self.strokes.drain(..).collect::<Vec<_>>().join(" "),
            when: when.to_owned(),
        })
    }

    /// Exits capture mode without mutating bindings.
    pub(crate) fn cancel(&mut self) {
        self.active = false;
        self.action_id.clear();
        self.strokes.clear();
        self.conflict_warning = None;
    }
}

/// Detects another binding sharing the same chord and overlapping `when` scope.
#[must_use]
pub(crate) fn detect_binding_conflict<'a>(
    chord: &str,
    when: &str,
    self_action_id: &str,
    existing: &'a [RecordedBinding],
) -> Option<&'a str> {
    let target = chord.trim();
    if target.is_empty() {
        return None;
    }
    existing.iter().find_map(|b| {
        let same_chord = b.chord.eq_ignore_ascii_case(target);
        let different_action = b.action_id != self_action_id;
        let overlapping_when = b.when.is_empty() || when.is_empty() || b.when == when;
        (same_chord && different_action && overlapping_when).then_some(b.action_id.as_str())
    })
}

fn escape_json(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn unescape_json(s: &str) -> String {
    s.replace("\\\"", "\"").replace("\\\\", "\\")
}

fn extract_json_str<'a>(src: &'a str, key: &str) -> Option<&'a str> {
    let after_key = src.split_once(key)?.1;
    let after_colon = after_key.split_once(':')?.1.trim_start();
    let rest = after_colon.strip_prefix('"')?;
    let mut escaped = false;
    for (idx, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(&rest[..idx]);
        }
    }
    None
}
