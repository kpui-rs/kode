// @author kongweiguang
#![deny(unsafe_code)]

//! Public Vim modal vocabulary, cursor shapes, and bounded declarative keymap records.

use std::collections::BTreeMap;

use kode_core::services::{CommandId, InputEvent};

use super::handle_keys::VimHandleKeys;
pub use super::keymap::{VimKeymap, VimKeymapError, VimPendingState, VimStatus};
pub(super) use super::keymap::{PendingSubState, VimCommandLineKind, canonical_stroke};

/// Maximum accepted count for one Vim command, keeping repeated operations bounded.
pub const MAX_VIM_COUNT: u32 = 99_999;

/// Hard cap on nested Vim macro playback depth to prevent `qa@aq` stack overflow.
pub const MAX_MACRO_DEPTH: usize = 16;

/// Modifier bit used by normalized input events for Control.
pub const VIM_MODIFIER_CONTROL: u8 = 1;
/// Modifier bit used by normalized input events for Alt.
pub const VIM_MODIFIER_ALT: u8 = 2;
/// Modifier bit used by normalized input events for Shift.
pub const VIM_MODIFIER_SHIFT: u8 = 4;
/// Modifier bit used by normalized input events for Meta.
pub const VIM_MODIFIER_META: u8 = 8;

/// Lightweight line/column coordinate used by Vim marks and Visual-Block selections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VimDocPos {
    pub line: usize,
    pub col: usize,
}

/// Caret shape rendered by the editor host for the active Vim state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CursorShape {
    /// Solid character cell block (`Normal`, `Visual`, `VisualLine`, `VisualBlock`).
    #[default]
    Block,
    /// `2.0px` vertical bar (`Insert`).
    Bar,
    /// Half-height underline while an operator (`d`, `c`, `y`, etc.) awaits a motion.
    Underline,
}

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
    /// Rectangular columnwise selection mode (`Ctrl+V`).
    VisualBlock,
    /// Colon or search command-line mode.
    Command,
}

impl VimMode {
    /// Returns the uppercase statusbar pill label for this mode.
    #[must_use]
    pub const fn pill_label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Visual => "VISUAL",
            Self::VisualLine => "V-LINE",
            Self::VisualBlock => "V-BLOCK",
            Self::Command => "COMMAND",
        }
    }
}

/// Operator applied to a motion, text object, or active visual selection.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimOperator {
    Delete,
    Yank,
    Change,
    Indent,
    Outdent,
    Format,
    Lowercase,
    Uppercase,
    ToggleComment,
}

/// Scope modifier for a Vim text object (`i` inner vs `a` around).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextObjectScope {
    Inner,
    Around,
}

/// Supported delimiter/word families for Vim text objects.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimTextObjectKind {
    Word,
    BigWord,
    DoubleQuote,
    SingleQuote,
    Paren,
    Brace,
    Bracket,
    Tag,
}

/// Complete parsed text object specification such as `iw`, `i"`, `a(`, or `it`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VimTextObjectSpec {
    pub scope: TextObjectScope,
    pub kind: VimTextObjectKind,
}

/// Built-in motion understood by the modal provider.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimMotion {
    Left,
    Down,
    Up,
    Right,
    WordForward,
    WordBackward,
    WordEnd,
    BigWordForward,
    BigWordBackward,
    BigWordEnd,
    LineStart,
    LineEnd,
    FirstNonBlank,
    DocumentStart,
    DocumentEnd,
    MatchBracket,
    HalfPageDown,
    HalfPageUp,
    PageDown,
    PageUp,
    FindChar { ch: char, forward: bool, till: bool },
    RepeatFind { reverse: bool },
    VisualSelection,
}

/// Insert cursor placement requested by a normal-mode entry key.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimInsertPosition {
    BeforeCursor,
    AfterCursor,
    LineStart,
    LineEnd,
    OpenBelow,
    OpenAbove,
}

/// Search direction selected by `/` or `?`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VimSearchDirection {
    Forward,
    Backward,
}

/// Semantic result of one complete Vim input action.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VimAction {
    Motion { motion: VimMotion, count: Option<u32> },
    Operator {
        operator: VimOperator,
        motion: Option<VimMotion>,
        count: u32,
        linewise: bool,
    },
    TextObjectOperator {
        operator: VimOperator,
        spec: VimTextObjectSpec,
        count: u32,
    },
    SurroundAdd { spec: VimTextObjectSpec, ch: char },
    SurroundChange { from: char, to: char },
    SurroundDelete { ch: char },
    EnterInsert(VimInsertPosition),
    EnterVisual { linewise: bool },
    EnterVisualBlock,
    ExitVisual,
    Undo,
    Redo,
    Repeat,
    DeleteChar { count: u32, before: bool },
    Paste { register: char, before: bool },
    SelectRegister { name: char },
    SetMark { name: char },
    JumpMark { name: char, linewise: bool },
    StartMacroRecord { register: char },
    StopMacroRecord,
    PlayMacro { register: char, count: u32 },
    RepeatSearch { reverse: bool },
    Search { direction: VimSearchDirection, query: String },
    ExCommand(String),
    Command(CommandId),
}

/// Mutable state protected by the interceptor's synchronization boundary.
#[derive(Debug)]
pub(super) struct VimState {
    pub(super) mode: VimMode,
    pub(super) pending: VimPendingState,
    pub(super) keymap: VimKeymap,
    pub(super) handle_keys: VimHandleKeys,
    pub(super) command_line_kind: Option<VimCommandLineKind>,
    pub(super) last_action: Option<VimAction>,
    pub(super) pending_register: char,
    pub(super) last_find: Option<(char, bool, bool)>,
    pub(super) recording_macro: Option<char>,
    pub(super) macros: BTreeMap<char, Vec<InputEvent>>,
    pub(super) last_macro: Option<char>,
}

impl Default for VimState {
    fn default() -> Self {
        Self {
            mode: VimMode::Normal,
            pending: VimPendingState::default(),
            keymap: VimKeymap::default(),
            handle_keys: VimHandleKeys::default(),
            command_line_kind: None,
            last_action: None,
            pending_register: '"',
            last_find: None,
            recording_macro: None,
            macros: BTreeMap::new(),
            last_macro: None,
        }
    }
}

impl VimState {
    pub(super) fn status(&self) -> VimStatus {
        VimStatus {
            mode: self.mode,
            pending: self.pending.clone(),
            last_action: self.last_action.clone(),
            command_prefix: self.command_line_kind.map(VimCommandLineKind::prefix),
            recording_macro: self.recording_macro,
        }
    }
}
