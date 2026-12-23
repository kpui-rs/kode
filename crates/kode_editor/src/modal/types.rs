// @author kongweiguang
#![deny(unsafe_code)]

//! Public Vim modal vocabulary and bounded declarative keymap records.

use std::collections::BTreeMap;

use kode_core::services::CommandId;

/// Maximum accepted count for one Vim command, keeping repeated operations bounded.
pub const MAX_VIM_COUNT: u32 = 99_999;

/// Modifier bit used by normalized input events for Control.
pub const VIM_MODIFIER_CONTROL: u8 = 1;
/// Modifier bit used by normalized input events for Alt.
pub const VIM_MODIFIER_ALT: u8 = 2;
/// Modifier bit used by normalized input events for Shift.
pub const VIM_MODIFIER_SHIFT: u8 = 4;
/// Modifier bit used by normalized input events for Meta.
pub const VIM_MODIFIER_META: u8 = 8;

/// Active input mode owned by the Vim interceptor.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VimMode {
    /// Normal command and motion mode.
    #[default]
    Normal,
    /// Text input is delegated to the editor's normal text and IME pipeline.
    Insert,
    /// Characterwise selection mode.
    Visual,
    /// Linewise selection mode.
    VisualLine,
    /// Colon or search command-line mode.
    Command,
}

/// Operator applied to a motion or the active visual selection.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimOperator {
    /// Delete the selected range.
    Delete,
    /// Copy the selected range.
    Yank,
    /// Replace the selected range and enter Insert mode.
    Change,
}

/// Built-in motion understood by the modal provider.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimMotion {
    /// Move left by character.
    Left,
    /// Move down by line.
    Down,
    /// Move up by line.
    Up,
    /// Move right by character.
    Right,
    /// Move to the next word start.
    WordForward,
    /// Move to the previous word start.
    WordBackward,
    /// Move to the current or next word end.
    WordEnd,
    /// Move to the first column.
    LineStart,
    /// Move to the last column.
    LineEnd,
    /// Move to the first nonblank column.
    FirstNonBlank,
    /// Move to the first document line.
    DocumentStart,
    /// Move to the document end or a counted line.
    DocumentEnd,
    /// Use the active visual selection as an operator range.
    VisualSelection,
}

/// Insert cursor placement requested by a normal-mode entry key.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimInsertPosition {
    /// Insert before the cursor.
    BeforeCursor,
    /// Insert after the cursor.
    AfterCursor,
    /// Insert at the first column.
    LineStart,
    /// Insert at the end of the line.
    LineEnd,
    /// Open a new line below and insert.
    OpenBelow,
    /// Open a new line above and insert.
    OpenAbove,
}

/// Search direction selected by `/` or `?`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimSearchDirection {
    /// Search toward later document positions.
    Forward,
    /// Search toward earlier document positions.
    Backward,
}

/// Semantic result of one complete Vim input action.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VimAction {
    /// Apply a motion, optionally carrying a bounded user count.
    Motion {
        /// Motion selected by the input sequence.
        motion: VimMotion,
        /// Count supplied by the user, or `None` when no count was entered.
        count: Option<u32>,
    },
    /// Apply an operator to a motion or the active visual selection.
    Operator {
        /// Operation to apply.
        operator: VimOperator,
        /// Motion range, or `None` for a linewise doubled operator.
        motion: Option<VimMotion>,
        /// Bounded effective repetition count.
        count: u32,
        /// Whether the operation applies to complete lines.
        linewise: bool,
    },
    /// Enter Insert mode using the requested cursor placement.
    EnterInsert(VimInsertPosition),
    /// Enter or switch visual selection mode.
    EnterVisual {
        /// Whether selection boundaries are linewise.
        linewise: bool,
    },
    /// Leave either visual selection mode.
    ExitVisual,
    /// Request one undo step.
    Undo,
    /// Request one redo step.
    Redo,
    /// Request repetition of the previous completed edit.
    Repeat,
    /// Repeat the previous search direction, optionally inverted by `N`.
    RepeatSearch {
        /// Whether to reverse the previous search direction.
        reverse: bool,
    },
    /// Execute a completed search command line.
    Search {
        /// Search direction selected when the command line opened.
        direction: VimSearchDirection,
        /// Search query entered by the user.
        query: String,
    },
    /// Execute a completed colon command line.
    ExCommand(String),
    /// Dispatch a declarative modal mapping supplied by the host or an extension.
    Command(CommandId),
}

/// Error returned when a declarative modal mapping is malformed.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimKeymapError {
    /// The mapping is empty, too long, or contains an invalid key spelling.
    InvalidSequence,
    /// Insert-mode mappings must include a modifier on every stroke to preserve text entry.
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

    /// Returns the number of active mapping records.
    #[must_use]
    pub fn len(&self) -> usize {
        self.mappings.len()
    }

    /// Returns whether the keymap contains no mappings.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mappings.is_empty()
    }

    /// Finds an exact mapping for a mode and normalized input sequence.
    pub(super) fn exact(&self, mode: VimMode, sequence: &[String]) -> Option<&VimAction> {
        self.mappings.get(&(mode, sequence.to_vec()))
    }

    /// Checks whether a sequence is a strict prefix of a registered mapping.
    pub(super) fn has_longer_prefix(&self, mode: VimMode, sequence: &[String]) -> bool {
        self.mappings.keys().any(|(mapped_mode, mapped)| {
            *mapped_mode == mode && mapped.len() > sequence.len() && mapped.starts_with(sequence)
        })
    }
}

/// Read-only snapshot of the provider's mode and pending input state.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VimStatus {
    mode: VimMode,
    pending: VimPendingState,
    last_action: Option<VimAction>,
}

impl VimStatus {
    /// Returns the active mode.
    #[must_use]
    pub const fn mode(&self) -> VimMode {
        self.mode
    }

    /// Returns a snapshot of incomplete counts, operators, and command-line text.
    #[must_use]
    pub const fn pending(&self) -> &VimPendingState {
        &self.pending
    }

    /// Returns the most recently completed action until another event is intercepted.
    #[must_use]
    pub const fn last_action(&self) -> Option<&VimAction> {
        self.last_action.as_ref()
    }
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
}

impl VimPendingState {
    /// Returns the currently entered count, capped at [`MAX_VIM_COUNT`].
    #[must_use]
    pub const fn count(&self) -> Option<u32> {
        self.count
    }

    /// Returns the operator waiting for a motion.
    #[must_use]
    pub const fn operator(&self) -> Option<VimOperator> {
        self.operator
    }

    /// Returns the count entered before the pending operator.
    #[must_use]
    pub const fn operator_count(&self) -> Option<u32> {
        self.operator_count
    }

    /// Returns the current command or search text.
    #[must_use]
    pub fn command_line(&self) -> &str {
        &self.command_line
    }

    /// Returns whether any count, operator, mapping prefix, or `g` prefix is pending.
    #[must_use]
    pub fn has_pending_input(&self) -> bool {
        self.count.is_some()
            || self.operator.is_some()
            || !self.mapping_sequence.is_empty()
            || self.awaiting_g
    }

    /// Clears incomplete motion prefixes without changing command text or its owning mode.
    pub(super) fn clear_incomplete(&mut self) {
        self.count = None;
        self.operator = None;
        self.operator_count = None;
        self.mapping_sequence.clear();
        self.awaiting_g = false;
    }
}

/// Internal command-line purpose used to distinguish `:`, `/`, and `?` input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VimCommandLineKind {
    /// Colon command.
    Ex,
    /// Forward search.
    SearchForward,
    /// Backward search.
    SearchBackward,
}

/// Mutable state protected by the interceptor's synchronization boundary.
#[derive(Debug, Default)]
pub(super) struct VimState {
    pub(super) mode: VimMode,
    pub(super) pending: VimPendingState,
    pub(super) keymap: VimKeymap,
    pub(super) command_line_kind: Option<VimCommandLineKind>,
    pub(super) last_action: Option<VimAction>,
}

impl VimState {
    /// Creates a stable status snapshot without exposing mutable parser internals.
    pub(super) fn status(&self) -> VimStatus {
        VimStatus {
            mode: self.mode,
            pending: self.pending.clone(),
            last_action: self.last_action.clone(),
        }
    }
}

/// Parses a declarative mapping string into canonical modifier-aware strokes.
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

/// Canonicalizes one mapping stroke using the core keymap modifier-bit convention.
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

/// Applies stable spellings to common named keys used by platform adapters.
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

/// Emits modifier names in the same order used by `kode_core::workbench::KeySequence`.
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
