// @author kongweiguang
#![deny(unsafe_code)]

//! Declarative mode-aware Vim mapping storage and canonical stroke parsing.

use std::collections::BTreeMap;

use super::types::{
    CursorShape, TextObjectScope, VIM_MODIFIER_ALT, VIM_MODIFIER_CONTROL, VIM_MODIFIER_META,
    VIM_MODIFIER_SHIFT, VimAction, VimMode, VimOperator, VimTextObjectSpec,
};

/// Error returned when a declarative modal mapping is malformed.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimKeymapError {
    InvalidSequence,
    InsertMappingMustBeModified,
}

/// Declarative mode-aware mappings checked before built-in Vim bindings.
#[derive(Clone, Debug, Default)]
pub struct VimKeymap {
    mappings: BTreeMap<(VimMode, Vec<String>), VimAction>,
}

impl VimKeymap {
    /// Registers or replaces a mapping; whitespace separates up to eight normalized strokes.
    pub fn register_mapping(
        &mut self,
        mode: VimMode,
        lhs: &str,
        action: VimAction,
    ) -> Result<Option<VimAction>, VimKeymapError> {
        let sequence = parse_mapping(lhs)?;
        if mode == VimMode::Insert && sequence.iter().any(|stroke| !stroke.contains('+')) {
            return Err(VimKeymapError::InsertMappingMustBeModified);
        }
        Ok(self.mappings.insert((mode, sequence), action))
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.mappings.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mappings.is_empty()
    }

    pub(super) fn exact(&self, mode: VimMode, sequence: &[String]) -> Option<&VimAction> {
        self.mappings.get(&(mode, sequence.to_vec()))
    }

    pub(super) fn has_longer_prefix(&self, mode: VimMode, sequence: &[String]) -> bool {
        self.mappings.keys().any(|(mapped_mode, mapped)| {
            *mapped_mode == mode && mapped.len() > sequence.len() && mapped.starts_with(sequence)
        })
    }
}

fn parse_mapping(source: &str) -> Result<Vec<String>, VimKeymapError> {
    let strokes = source
        .split_whitespace()
        .map(parse_mapping_stroke)
        .collect::<Result<Vec<_>, _>>()?;
    if strokes.is_empty() || strokes.len() > 8 {
        return Err(VimKeymapError::InvalidSequence);
    }
    Ok(strokes)
}

fn parse_mapping_stroke(source: &str) -> Result<String, VimKeymapError> {
    let mut modifiers = 0_u8;
    let mut key = None;
    for part in source.split('+') {
        if part.is_empty() {
            return Err(VimKeymapError::InvalidSequence);
        }
        let lowered = part.to_ascii_lowercase();
        let bit = match lowered.as_str() {
            "ctrl" | "control" => Some(VIM_MODIFIER_CONTROL),
            "alt" => Some(VIM_MODIFIER_ALT),
            "shift" => Some(VIM_MODIFIER_SHIFT),
            "meta" | "cmd" | "super" => Some(VIM_MODIFIER_META),
            _ => None,
        };
        if let Some(bit) = bit {
            if modifiers & bit != 0 {
                return Err(VimKeymapError::InvalidSequence);
            }
            modifiers |= bit;
        } else if key.replace(lowered).is_some() {
            return Err(VimKeymapError::InvalidSequence);
        }
    }
    let Some(mut key) = key else {
        return Err(VimKeymapError::InvalidSequence);
    };
    if key.len() > 64 || key.chars().any(char::is_whitespace) {
        return Err(VimKeymapError::InvalidSequence);
    }
    if source
        .split('+')
        .any(|part| part.len() == 1 && part.as_bytes()[0].is_ascii_uppercase())
    {
        modifiers |= VIM_MODIFIER_SHIFT;
    }
    key = canonical_special_key(&key).to_owned();
    if key.is_empty() {
        return Err(VimKeymapError::InvalidSequence);
    }
    Ok(canonical_stroke(&key, modifiers))
}

fn canonical_special_key(key: &str) -> &str {
    match key {
        "esc" | "escape" => "escape",
        "return" | "enter" => "enter",
        "space" => "space",
        "backspace" => "backspace",
        "delete" => "delete",
        "tab" => "tab",
        _ => key,
    }
}

pub(super) fn canonical_stroke(key: &str, modifiers: u8) -> String {
    let mut output = String::new();
    for (bit, name) in [
        (VIM_MODIFIER_CONTROL, "ctrl"),
        (VIM_MODIFIER_ALT, "alt"),
        (VIM_MODIFIER_SHIFT, "shift"),
        (VIM_MODIFIER_META, "meta"),
    ] {
        if modifiers & bit != 0 {
            if !output.is_empty() {
                output.push('+');
            }
            output.push_str(name);
        }
    }
    if !output.is_empty() {
        output.push('+');
    }
    output.push_str(key);
    output
}

/// Read-only snapshot of the provider's mode, cursor shape, and pending input state.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VimStatus {
    pub(super) mode: VimMode,
    pub(super) pending: VimPendingState,
    pub(super) last_action: Option<VimAction>,
    pub(super) command_prefix: Option<char>,
    pub(super) recording_macro: Option<char>,
}

impl VimStatus {
    #[must_use]
    pub const fn mode(&self) -> VimMode {
        self.mode
    }

    #[must_use]
    pub const fn pending(&self) -> &VimPendingState {
        &self.pending
    }

    #[must_use]
    pub const fn last_action(&self) -> Option<&VimAction> {
        self.last_action.as_ref()
    }

    #[must_use]
    pub const fn pill_label(&self) -> &'static str {
        self.mode.pill_label()
    }

    #[must_use]
    pub const fn command_prefix(&self) -> Option<char> {
        self.command_prefix
    }

    #[must_use]
    pub const fn recording_macro(&self) -> Option<char> {
        self.recording_macro
    }

    /// Computes caret shape (`Bar` in Insert, `Underline` on pending operator, `Block` otherwise).
    #[must_use]
    pub const fn cursor_shape(&self) -> CursorShape {
        if matches!(self.mode, VimMode::Insert) {
            CursorShape::Bar
        } else if self.pending.operator.is_some() {
            CursorShape::Underline
        } else {
            CursorShape::Block
        }
    }
}

/// Multi-key prefix sub-state awaiting a follow-up character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PendingSubState {
    FindChar { forward: bool, till: bool },
    TextObject { scope: TextObjectScope },
    Register,
    SetMark,
    JumpMark { linewise: bool },
    RecordMacro,
    PlayMacro,
    SurroundAddObj { scope: Option<TextObjectScope> },
    SurroundAddChar { spec: VimTextObjectSpec },
    SurroundChangeFrom,
    SurroundChangeTo { from: char },
    SurroundDelete,
}

/// Read-only snapshot of incomplete modal input.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VimPendingState {
    pub(super) count: Option<u32>,
    pub(super) operator: Option<VimOperator>,
    pub(super) operator_count: Option<u32>,
    pub(super) command_line: String,
    pub(super) mapping_sequence: Vec<String>,
    pub(super) awaiting_g: bool,
    pub(super) sub: Option<PendingSubState>,
    pub(super) display_seq: String,
}

impl VimPendingState {
    #[must_use]
    pub const fn count(&self) -> Option<u32> {
        self.count
    }

    #[must_use]
    pub const fn operator(&self) -> Option<VimOperator> {
        self.operator
    }

    #[must_use]
    pub const fn operator_count(&self) -> Option<u32> {
        self.operator_count
    }

    #[must_use]
    pub fn command_line(&self) -> &str {
        &self.command_line
    }

    #[must_use]
    pub fn display_seq(&self) -> &str {
        &self.display_seq
    }

    #[must_use]
    pub fn has_pending_input(&self) -> bool {
        self.count.is_some()
            || self.operator.is_some()
            || !self.mapping_sequence.is_empty()
            || self.awaiting_g
            || self.sub.is_some()
    }

    pub(super) fn clear_incomplete(&mut self) {
        self.count = None;
        self.operator = None;
        self.operator_count = None;
        self.mapping_sequence.clear();
        self.awaiting_g = false;
        self.sub = None;
        self.display_seq.clear();
    }
}

/// Internal command-line purpose used to distinguish `:`, `/`, and `?` input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VimCommandLineKind {
    Ex,
    SearchForward,
    SearchBackward,
}

impl VimCommandLineKind {
    pub(super) const fn prefix(self) -> char {
        match self {
            Self::Ex => ':',
            Self::SearchForward => '/',
            Self::SearchBackward => '?',
        }
    }
}
