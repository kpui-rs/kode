// @author kongweiguang
#![deny(unsafe_code)]

//! Context-aware key sequences with normalized multi-stroke chords.

pub mod catalog;
pub mod conflict;
pub mod when;

use std::fmt;

use crate::services::{CommandId, ContextPredicate};

const MOD_CONTROL: u8 = 1;
const MOD_ALT: u8 = 2;
const MOD_SHIFT: u8 = 4;
const MOD_META: u8 = 8;
const MOD_PRIMARY: u8 = 16;

/// Target operating system used to resolve the logical Primary shortcut modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOsProfile {
    Windows,
    Linux,
    Macos,
}

impl TargetOsProfile {
    /// Returns the compile target profile, mapping other Unix targets to Linux shortcuts.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// One normalized key stroke, including modifier bits and a lowercase key name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyStroke {
    modifiers: u8,
    key: String,
}

impl KeyStroke {
    /// Returns the normalized key name.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Returns whether the logical Primary modifier is active.
    #[must_use]
    pub const fn primary(&self) -> bool {
        self.modifiers & MOD_PRIMARY != 0
    }

    /// Resolves Primary to the physical platform modifier for shortcut matching.
    #[must_use]
    pub fn resolve_for_target(&self, target: TargetOsProfile) -> Self {
        let mut modifiers = self.modifiers & !MOD_PRIMARY;
        if self.primary() {
            modifiers |= match target {
                TargetOsProfile::Windows | TargetOsProfile::Linux => MOD_CONTROL,
                TargetOsProfile::Macos => MOD_META,
            };
        }
        Self {
            modifiers,
            key: self.key.clone(),
        }
    }

    /// Returns whether the Control modifier is active.
    #[must_use]
    pub const fn control(&self) -> bool {
        self.modifiers & MOD_CONTROL != 0
    }

    /// Returns whether the Alt modifier is active.
    #[must_use]
    pub const fn alt(&self) -> bool {
        self.modifiers & MOD_ALT != 0
    }

    /// Returns whether the Shift modifier is active.
    #[must_use]
    pub const fn shift(&self) -> bool {
        self.modifiers & MOD_SHIFT != 0
    }

    /// Returns whether the Meta modifier is active.
    #[must_use]
    pub const fn meta(&self) -> bool {
        self.modifiers & MOD_META != 0
    }
}

/// A one to eight stroke sequence; multiple strokes represent a chord.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeySequence(Vec<KeyStroke>);

impl KeySequence {
    /// Parses and normalizes spellings such as `ctrl+k ctrl+p`.
    pub fn parse(source: &str) -> Result<Self, KeymapError> {
        let strokes = source
            .split_whitespace()
            .map(parse_stroke)
            .collect::<Result<Vec<_>, _>>()?;
        if strokes.is_empty() || strokes.len() > 8 {
            return Err(KeymapError::InvalidSequence);
        }
        Ok(Self(strokes))
    }

    /// Returns the input sequence with Primary resolved for a target operating system.
    #[must_use]
    pub fn resolve_for_target(&self, target: TargetOsProfile) -> Self {
        Self(
            self.0
                .iter()
                .map(|stroke| stroke.resolve_for_target(target))
                .collect(),
        )
    }

    /// Returns all strokes in chord order.
    #[must_use]
    pub fn strokes(&self) -> &[KeyStroke] {
        &self.0
    }
}

impl fmt::Display for KeySequence {
    /// Formats the stable normalized chord spelling used in diagnostics and UI labels.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, stroke) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str(" ")?;
            }
            let mut first = true;
            for (enabled, name) in [
                (stroke.primary(), "primary"),
                (stroke.control(), "ctrl"),
                (stroke.alt(), "alt"),
                (stroke.shift(), "shift"),
                (stroke.meta(), "meta"),
            ] {
                if enabled {
                    if !first {
                        formatter.write_str("+")?;
                    }
                    formatter.write_str(name)?;
                    first = false;
                }
            }
            if !first {
                formatter.write_str("+")?;
            }
            formatter.write_str(&stroke.key)?;
        }
        Ok(())
    }
}

/// A single command binding with an existing frozen context predicate.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct KeymapBinding {
    sequence: KeySequence,
    command: CommandId,
    when: ContextPredicate,
}

impl KeymapBinding {
    /// Creates a validated binding from a normalized sequence and command identity.
    #[must_use]
    pub fn new(sequence: KeySequence, command: CommandId, when: ContextPredicate) -> Self {
        Self {
            sequence,
            command,
            when,
        }
    }

    /// Returns the input sequence.
    #[must_use]
    pub fn sequence(&self) -> &KeySequence {
        &self.sequence
    }

    /// Returns the frozen command identity.
    #[must_use]
    pub fn command(&self) -> &CommandId {
        &self.command
    }

    /// Returns the context predicate evaluated by `ContextKeyService`.
    #[must_use]
    pub fn when(&self) -> &ContextPredicate {
        &self.when
    }
}

/// Invalid key sequence or modifier spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeymapError {
    /// A sequence is empty, too long, or has no key after modifiers.
    InvalidSequence,
    /// A modifier is unknown or appears more than once in one stroke.
    InvalidModifier,
}

impl fmt::Display for KeymapError {
    /// Keeps modifier parse failures compact and deterministic for diagnostics.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid keymap: {self:?}")
    }
}

impl std::error::Error for KeymapError {}

/// Normalizes a modifier chord so spelling order cannot change lookup identity.
fn parse_stroke(source: &str) -> Result<KeyStroke, KeymapError> {
    let parts: Vec<&str> = source.split('+').collect();
    if parts.is_empty() || parts.iter().any(|part| part.is_empty()) {
        return Err(KeymapError::InvalidSequence);
    }
    let mut modifiers = 0_u8;
    let mut key = None;
    for part in parts {
        let normalized = part.to_ascii_lowercase();
        let mask = match normalized.as_str() {
            "primary" => Some(MOD_PRIMARY),
            "ctrl" | "control" => Some(MOD_CONTROL),
            "alt" => Some(MOD_ALT),
            "shift" => Some(MOD_SHIFT),
            "meta" | "cmd" | "super" => Some(MOD_META),
            _ => None,
        };
        if let Some(mask) = mask {
            if modifiers & mask != 0 {
                return Err(KeymapError::InvalidModifier);
            }
            modifiers |= mask;
        } else if key.replace(normalized).is_some() {
            return Err(KeymapError::InvalidSequence);
        }
    }
    let Some(key) = key else {
        return Err(KeymapError::InvalidSequence);
    };
    if key.trim().is_empty() || key.chars().any(char::is_whitespace) {
        return Err(KeymapError::InvalidSequence);
    }
    Ok(KeyStroke { modifiers, key })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms Primary resolves per target while physical Ctrl remains distinct on macOS.
    #[test]
    fn primary_modifier_resolves_without_rewriting_physical_control() {
        let primary = KeySequence::parse("primary+s")
            .unwrap_or_else(|error| panic!("primary sequence failed: {error}"));
        for (profile, expected) in [
            (TargetOsProfile::Windows, "ctrl+s"),
            (TargetOsProfile::Linux, "ctrl+s"),
            (TargetOsProfile::Macos, "meta+s"),
        ] {
            assert_eq!(primary.resolve_for_target(profile).to_string(), expected);
        }
        let terminal_control = KeySequence::parse("ctrl+c")
            .unwrap_or_else(|error| panic!("terminal sequence failed: {error}"));
        assert_eq!(
            terminal_control.resolve_for_target(TargetOsProfile::Macos),
            terminal_control
        );
    }

    /// Confirms modifier ordering and chord boundaries normalize deterministically.
    #[test]
    fn key_sequence_normalizes_chords() {
        let sequence = match KeySequence::parse("Shift+Ctrl+K ctrl+p") {
            Ok(sequence) => sequence,
            Err(error) => panic!("unexpected keymap error: {error}"),
        };
        assert_eq!(sequence.to_string(), "ctrl+shift+k ctrl+p");
        assert_eq!(sequence.strokes().len(), 2);
        assert!(sequence.strokes()[0].control());
        assert!(sequence.strokes()[0].shift());
    }
}
