// @author kongweiguang
#![deny(unsafe_code)]

//! JSONC keymap preset loader, layered unbind merger, and context-aware resolver.

use std::fmt;

use super::conflict::{KeymapConflict, detect_conflicts, is_strict_prefix};
use super::when::parse_when_expression;
use super::{KeySequence, TargetOsProfile};
use crate::services::{ContextKeyService, ContextPredicate};
use crate::workbench::jsonc::{JsonValue, JsonValueKind, JsoncParser};

/// Precedence layer for keymap entries (later tiers override earlier tiers).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeymapTier {
    /// Built-in preset bundled under `apps/kode/assets/keymaps/`.
    Default = 0,
    /// Per-user override (`keybindings.jsonc`).
    User = 1,
    /// Workspace-local override (`.kode/keybindings.jsonc`).
    Workspace = 2,
}

/// One parsed entry from a JSONC keymap preset or user `keybindings.jsonc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapPresetEntry {
    /// Key chord spelling (e.g. `"ctrl+shift+n"`, `"ctrl+k ctrl+p"`, `"double-shift"`).
    pub key: String,
    /// Target command id, or empty when `unbind` is true and no specific command is named.
    pub command: String,
    /// Optional `when` predicate source expression.
    pub when: String,
    /// Optional display label override (defaults to normalized sequence spelling).
    pub label: Option<String>,
    /// Commands this binding intentionally yields to on prefix/exact overlaps.
    pub yields_to: Vec<String>,
    /// True when the entry unbinds via `"command": []` or `"command": "-<id>"`.
    pub unbind: bool,
    /// One-based source line for diagnostics.
    pub line: usize,
    /// One-based source column for diagnostics.
    pub column: usize,
}

/// One resolved binding inside an `EffectiveKeymap`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedKeyBinding {
    sequence: KeySequence,
    display_label: String,
    command: String,
    when: ContextPredicate,
    when_source: String,
    yields_to: Vec<String>,
    tier: KeymapTier,
    order: usize,
}

impl ResolvedKeyBinding {
    /// Returns the normalized chord sequence.
    #[must_use]
    pub const fn sequence(&self) -> &KeySequence {
        &self.sequence
    }

    /// Returns the human-readable shortcut label.
    #[must_use]
    pub fn display_label(&self) -> &str {
        &self.display_label
    }

    /// Returns the bound command identifier.
    #[must_use]
    pub fn command(&self) -> &str {
        &self.command
    }

    /// Returns the compiled context predicate.
    #[must_use]
    pub const fn when(&self) -> &ContextPredicate {
        &self.when
    }

    /// Returns the original `when` source string.
    #[must_use]
    pub fn when_source(&self) -> &str {
        &self.when_source
    }

    /// Returns explicit `yields_to` command identifiers.
    #[must_use]
    pub fn yields_to(&self) -> &[String] {
        &self.yields_to
    }

    /// Returns the originating precedence tier.
    #[must_use]
    pub const fn tier(&self) -> KeymapTier {
        self.tier
    }
}

/// Source-positioned error returned when parsing or compiling keymap JSONC files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapLoadError {
    line: usize,
    column: usize,
    message: String,
}

impl KeymapLoadError {
    /// Returns the one-based source line.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Returns the one-based source column.
    #[must_use]
    pub const fn column(&self) -> usize {
        self.column
    }

    /// Returns the diagnostic message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for KeymapLoadError {
    /// Formats `line:col: message` for diagnostics and user notifications.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for KeymapLoadError {}

/// Parses a JSONC keymap file (either a root array or `{ "bindings": [...] }`).
pub fn parse_keymap_jsonc(source: &str) -> Result<Vec<KeymapPresetEntry>, KeymapLoadError> {
    let root = JsoncParser
        .parse(source)
        .map_err(|err| KeymapLoadError {
        line: err.line(),
        column: err.column(),
        message: err.to_string(),
    })?;
    let items = match root.kind() {
        JsonValueKind::Array(list) => list.as_slice(),
        JsonValueKind::Object(map) => map
            .get("bindings")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| KeymapLoadError {
                line: root.line(),
                column: root.column(),
                message: "keymap object must contain a 'bindings' array".to_owned(),
            })?,
        _ => {
            return Err(KeymapLoadError {
                line: root.line(),
                column: root.column(),
                message: "keymap root must be an array or object with 'bindings'".to_owned(),
            });
        }
    };

    let mut entries = Vec::with_capacity(items.len());
    for item in items {
        entries.push(parse_entry(item)?);
    }
    Ok(entries)
}

fn parse_entry(value: &JsonValue) -> Result<KeymapPresetEntry, KeymapLoadError> {
    let line = value.line();
    let column = value.column();
    let key = value
        .get("key")
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| KeymapLoadError {
            line,
            column,
            message: "binding entry requires non-empty string field 'key'".to_owned(),
        })?
        .to_owned();

    let (command, unbind) = match value.get("command") {
        Some(cmd_val) => match cmd_val.kind() {
            JsonValueKind::Array(arr) if arr.is_empty() => (String::new(), true),
            JsonValueKind::String(raw) => {
                let trimmed = raw.trim();
                if let Some(stripped) = trimmed.strip_prefix('-') {
                    (stripped.trim().to_owned(), true)
                } else if trimmed.is_empty() {
                    return Err(KeymapLoadError {
                        line: cmd_val.line(),
                        column: cmd_val.column(),
                        message: "binding 'command' must not be empty".to_owned(),
                    });
                } else {
                    (trimmed.to_owned(), false)
                }
            }
            _ => {
                return Err(KeymapLoadError {
                    line: cmd_val.line(),
                    column: cmd_val.column(),
                    message: "binding 'command' must be a string or empty array []".to_owned(),
                });
            }
        },
        None => {
            return Err(KeymapLoadError {
                line,
                column,
                message: "binding entry requires field 'command'".to_owned(),
            });
        }
    };

    let when = value
        .get("when")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let label = value
        .get("label")
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let yields_to = value
        .get("yields_to")
        .and_then(JsonValue::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(JsonValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    Ok(KeymapPresetEntry {
        key,
        command,
        when,
        label,
        yields_to,
        unbind,
        line,
        column,
    })
}

/// Merged, validated keymap across Default -> User -> Workspace precedence layers.
#[derive(Clone, Debug)]
pub struct EffectiveKeymap {
    bindings: Vec<ResolvedKeyBinding>,
    target: TargetOsProfile,
}

impl EffectiveKeymap {
    /// Returns an empty keymap for the supplied OS profile.
    #[must_use]
    pub const fn empty(target: TargetOsProfile) -> Self {
        Self {
            bindings: Vec::new(),
            target,
        }
    }

    /// Compiles and merges preset, user, and workspace layers, applying unbind entries.
    pub fn from_layers(
        default_entries: &[KeymapPresetEntry],
        user_entries: &[KeymapPresetEntry],
        workspace_entries: &[KeymapPresetEntry],
        target: TargetOsProfile,
    ) -> Result<Self, KeymapLoadError> {
        let mut bindings = Vec::with_capacity(
            default_entries.len() + user_entries.len() + workspace_entries.len(),
        );
        let mut order = 0_usize;
        for (tier, entries) in [
            (KeymapTier::Default, default_entries),
            (KeymapTier::User, user_entries),
            (KeymapTier::Workspace, workspace_entries),
        ] {
            for entry in entries {
                let sequence = KeySequence::parse(&entry.key).map_err(|err| KeymapLoadError {
                    line: entry.line,
                    column: entry.column,
                    message: format!("invalid key sequence '{}': {err}", entry.key),
                })?;
                let resolved_seq = sequence.resolve_for_target(target);
                if entry.unbind {
                    bindings.retain(|existing: &ResolvedKeyBinding| {
                        let same_key = existing.sequence().resolve_for_target(target) == resolved_seq;
                        let same_cmd = entry.command.is_empty() || existing.command() == entry.command;
                        !(same_key && same_cmd)
                    });
                    continue;
                }
                let when = parse_when_expression(&entry.when).map_err(|err| KeymapLoadError {
                    line: entry.line,
                    column: entry.column,
                    message: format!("invalid when expression '{}': {err}", entry.when),
                })?;
                let display_label = entry
                    .label
                    .clone()
                    .unwrap_or_else(|| format_sequence_label(&resolved_seq));
                bindings.push(ResolvedKeyBinding {
                    sequence,
                    display_label,
                    command: entry.command.clone(),
                    when,
                    when_source: entry.when.clone(),
                    yields_to: entry.yields_to.clone(),
                    tier,
                    order,
                });
                order += 1;
            }
        }
        Ok(Self { bindings, target })
    }

    /// Returns all active merged bindings in deterministic layer order.
    #[must_use]
    pub fn bindings(&self) -> &[ResolvedKeyBinding] {
        &self.bindings
    }

    /// Resolves a physical key sequence under `context`, preferring higher tier and later order.
    #[must_use]
    pub fn resolve(&self, sequence: &KeySequence, context: &ContextKeyService) -> Option<&str> {
        let physical = sequence.resolve_for_target(self.target);
        self.bindings
            .iter()
            .filter(|b| {
                b.sequence.resolve_for_target(self.target) == physical
                    && context.evaluate(&b.when)
            })
            .max_by(|left, right| left.tier.cmp(&right.tier).then_with(|| left.order.cmp(&right.order)))
            .map(ResolvedKeyBinding::command)
    }

    /// Reports whether `prefix` leads into a longer chord currently active in `context`.
    #[must_use]
    pub fn is_chord_prefix(&self, prefix: &KeySequence, context: &ContextKeyService) -> bool {
        let physical = prefix.resolve_for_target(self.target);
        self.bindings.iter().any(|b| {
            context.evaluate(&b.when)
                && is_strict_prefix(&physical, &b.sequence.resolve_for_target(self.target))
        })
    }

    /// Returns the effective display label for `command_id` (highest tier wins).
    #[must_use]
    pub fn shortcut_for(&self, command_id: &str) -> Option<&str> {
        self.bindings
            .iter()
            .filter(|b| b.command == command_id)
            .max_by(|left, right| left.tier.cmp(&right.tier).then_with(|| left.order.cmp(&right.order)))
            .map(ResolvedKeyBinding::display_label)
    }

    /// Detects exact duplicate and chord-prefix conflicts inside the effective keymap.
    #[must_use]
    pub fn conflicts(&self) -> Vec<KeymapConflict> {
        detect_conflicts(&self.bindings, self.target)
    }
}

/// Formats a normalized `KeySequence` into human-readable UI badge text (e.g. `Ctrl+Shift+N`).
#[must_use]
pub fn format_sequence_label(sequence: &KeySequence) -> String {
    let mut out = String::new();
    for (idx, stroke) in sequence.strokes().iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        if stroke.control() {
            out.push_str("Ctrl+");
        }
        if stroke.alt() {
            out.push_str("Alt+");
        }
        if stroke.shift() {
            out.push_str("Shift+");
        }
        if stroke.meta() {
            out.push_str("Meta+");
        }
        let key_name = match stroke.key() {
            "double-shift" => "Double Shift".to_owned(),
            "escape" | "esc" => "Esc".to_owned(),
            "home" => "Home".to_owned(),
            other if other.len() == 1 => other.to_ascii_uppercase(),
            other if other.starts_with('f') && other[1..].chars().all(|c| c.is_ascii_digit()) => {
                other.to_ascii_uppercase()
            }
            other => other.to_owned(),
        };
        out.push_str(&key_name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::ContextKey;
    use crate::workbench::keymap::conflict::KeymapConflictKind;

    /// Confirms user overrides support unbind (`[]` / `-cmd`), chords, and `when` precedence.
    #[test]
    fn layers_apply_unbind_context_and_detect_chord_prefixes() {
        let defaults = parse_keymap_jsonc(
            r#"{
                "bindings": [
                    { "key": "ctrl+k", "command": "git.commit", "when": "" },
                    { "key": "ctrl+s", "command": "file.save", "when": "editorFocus" }
                ]
            }"#,
        )
        .unwrap_or_else(|err| panic!("default parse failed: {err}"));
        let user = parse_keymap_jsonc(
            r#"[
                { "key": "ctrl+k", "command": [] },
                { "key": "ctrl+k ctrl+c", "command": "editor.comment", "when": "editorFocus" },
                { "key": "ctrl+k", "command": "git.commit.alt", "when": "!editorFocus" }
            ]"#,
        )
        .unwrap_or_else(|err| panic!("user parse failed: {err}"));

        let keymap = EffectiveKeymap::from_layers(&defaults, &user, &[], TargetOsProfile::Windows)
            .unwrap_or_else(|err| panic!("merge failed: {err}"));
        let editor_focus = ContextKey::<bool>::new("editorFocus");
        let mut ctx = ContextKeyService::default();
        ctx.set(&editor_focus, true);

        let ctrl_k = KeySequence::parse("ctrl+k").unwrap_or_else(|e| panic!("{e}"));
        let chord = KeySequence::parse("ctrl+k ctrl+c").unwrap_or_else(|e| panic!("{e}"));
        assert!(keymap.is_chord_prefix(&ctrl_k, &ctx));
        assert_eq!(keymap.resolve(&chord, &ctx), Some("editor.comment"));
        assert_eq!(keymap.shortcut_for("git.commit"), None);
        assert_eq!(keymap.shortcut_for("git.commit.alt"), Some("Ctrl+K"));

        // Disjoint contexts (`editorFocus` vs `!editorFocus`) produce zero conflicts.
        assert!(keymap.conflicts().is_empty());

        // Overlapping contexts on a single-stroke prefix and multi-stroke chord MUST conflict.
        let overlapping = parse_keymap_jsonc(
            r#"[
                { "key": "ctrl+k ctrl+c", "command": "editor.comment", "when": "editorFocus" },
                { "key": "ctrl+k", "command": "git.commit.alt", "when": "" }
            ]"#,
        )
        .unwrap_or_else(|err| panic!("overlap parse failed: {err}"));
        let overlap_map =
            EffectiveKeymap::from_layers(&defaults, &overlapping, &[], TargetOsProfile::Windows)
                .unwrap_or_else(|err| panic!("overlap merge failed: {err}"));
        let conflicts = overlap_map.conflicts();
        assert!(conflicts.iter().any(|c| c.kind == KeymapConflictKind::ChordPrefix));
    }
}
