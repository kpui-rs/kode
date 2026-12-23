// @author kongweiguang
#![deny(unsafe_code)]

//! Normalized key parsing and bounded Vim command composition.

use kode_core::services::{InputDisposition, InputEvent};

use super::input::{
    MAX_COMMAND_LINE_BYTES, NormalizedStroke, command_text, is_ime_event, normalize_event,
};
use super::types::{
    MAX_VIM_COUNT, VIM_MODIFIER_ALT, VIM_MODIFIER_CONTROL, VIM_MODIFIER_META, VimAction,
    VimCommandLineKind, VimInsertPosition, VimMode, VimMotion, VimOperator, VimSearchDirection,
    VimState,
};

/// Interprets one normalized input event without claiming IME composition keys.
pub(super) fn intercept(state: &mut VimState, event: &InputEvent) -> InputDisposition {
    state.last_action = None;
    if is_ime_event(&event.key) {
        return InputDisposition::Continue;
    }
    let Some(stroke) = normalize_event(event) else {
        state.pending.clear_incomplete();
        return InputDisposition::Continue;
    };
    if stroke.key == "escape" {
        state.mode = VimMode::Normal;
        state.pending = Default::default();
        state.command_line_kind = None;
        return InputDisposition::Consumed;
    }
    match resolve_mapping(state, &stroke.spelling) {
        MappingResult::Action(action) => return finish_action(state, action),
        MappingResult::Pending => return InputDisposition::Pending,
        MappingResult::NoMatch => {}
    }
    match state.mode {
        VimMode::Insert => InputDisposition::Continue,
        VimMode::Command => handle_command_line(state, event, &stroke),
        VimMode::Normal | VimMode::Visual | VimMode::VisualLine => handle_modal_key(state, &stroke),
    }
}

/// Applies one key in a modal mode, resetting failed prefixes before retrying that key.
fn handle_modal_key(state: &mut VimState, stroke: &NormalizedStroke) -> InputDisposition {
    if state.pending.awaiting_g {
        if stroke.key == "g" && stroke.modifiers == 0 {
            state.pending.awaiting_g = false;
            return apply_motion(state, VimMotion::DocumentStart);
        }
        state.pending.clear_incomplete();
        return handle_modal_key(state, stroke);
    }
    if stroke.modifiers == 0 && is_count_digit(&stroke.key) {
        let digit = stroke.key.as_bytes()[0] - b'0';
        if digit != 0 || state.pending.count.is_some() {
            let previous = state.pending.count.unwrap_or(0);
            state.pending.count = Some(
                previous
                    .saturating_mul(10)
                    .saturating_add(u32::from(digit))
                    .min(MAX_VIM_COUNT),
            );
            return InputDisposition::Pending;
        }
    }
    if stroke.modifiers == 0
        && let Some(operator) = operator_for_key(&stroke.key)
    {
        return apply_operator_key(state, operator);
    }
    if stroke.modifiers == 0 && stroke.key == "g" {
        state.pending.awaiting_g = true;
        return InputDisposition::Pending;
    }
    if let Some(motion) = motion_for_stroke(stroke) {
        return apply_motion(state, motion);
    }
    if has_no_non_shift_modifiers(stroke) {
        match stroke.key.as_str() {
            ":" => return enter_command_line(state, VimCommandLineKind::Ex),
            "/" => return enter_command_line(state, VimCommandLineKind::SearchForward),
            "?" => return enter_command_line(state, VimCommandLineKind::SearchBackward),
            _ => {}
        }
    }
    if state.mode == VimMode::Normal {
        if let Some(position) = insert_position(&stroke.spelling) {
            return finish_action(state, VimAction::EnterInsert(position));
        }
        match stroke.spelling.as_str() {
            "v" => return toggle_visual(state, false),
            "shift+v" => return toggle_visual(state, true),
            "u" => return finish_action(state, VimAction::Undo),
            "ctrl+r" => return finish_action(state, VimAction::Redo),
            "." => return finish_action(state, VimAction::Repeat),
            "n" => return finish_action(state, VimAction::RepeatSearch { reverse: false }),
            "shift+n" => return finish_action(state, VimAction::RepeatSearch { reverse: true }),
            _ => {}
        }
    } else if has_no_non_shift_modifiers(stroke) {
        match stroke.spelling.as_str() {
            "v" => return toggle_visual(state, false),
            "shift+v" => return toggle_visual(state, true),
            _ => {}
        }
    }
    if state.pending.has_pending_input() {
        state.pending.clear_incomplete();
        return handle_modal_key(state, stroke);
    }
    InputDisposition::Continue
}

/// Captures an operator or resolves repeated operators as linewise actions.
fn apply_operator_key(state: &mut VimState, operator: VimOperator) -> InputDisposition {
    if state.mode != VimMode::Normal {
        let linewise = state.mode == VimMode::VisualLine;
        let count = state.pending.count.take().unwrap_or(1);
        return finish_action(
            state,
            VimAction::Operator {
                operator,
                motion: Some(VimMotion::VisualSelection),
                count,
                linewise,
            },
        );
    }
    if state.pending.operator == Some(operator) {
        let count = combined_count(state.pending.operator_count, state.pending.count);
        return finish_action(
            state,
            VimAction::Operator {
                operator,
                motion: None,
                count,
                linewise: true,
            },
        );
    }
    if state.pending.operator.is_some() {
        state.pending.clear_incomplete();
        return apply_operator_key(state, operator);
    }
    state.pending.operator = Some(operator);
    state.pending.operator_count = state.pending.count.take();
    InputDisposition::Pending
}

/// Applies a motion directly or completes an operator-motion pair.
fn apply_motion(state: &mut VimState, motion: VimMotion) -> InputDisposition {
    if let Some(operator) = state.pending.operator {
        let count = combined_count(state.pending.operator_count, state.pending.count);
        return finish_action(
            state,
            VimAction::Operator {
                operator,
                motion: Some(motion),
                count,
                linewise: false,
            },
        );
    }
    let count = state.pending.count.take();
    finish_action(state, VimAction::Motion { motion, count })
}

/// Multiplies pre-operator and motion counts while keeping the result within the command limit.
fn combined_count(operator_count: Option<u32>, motion_count: Option<u32>) -> u32 {
    operator_count
        .unwrap_or(1)
        .saturating_mul(motion_count.unwrap_or(1))
        .min(MAX_VIM_COUNT)
}

/// Enters or switches visual mode and publishes its semantic transition.
fn toggle_visual(state: &mut VimState, linewise: bool) -> InputDisposition {
    let requested = if linewise {
        VimMode::VisualLine
    } else {
        VimMode::Visual
    };
    let mode = if state.mode == requested {
        VimMode::Normal
    } else {
        requested
    };
    state.mode = mode;
    state.pending.clear_incomplete();
    let action = if mode == VimMode::Normal {
        VimAction::ExitVisual
    } else {
        VimAction::EnterVisual {
            linewise: mode == VimMode::VisualLine,
        }
    };
    state.last_action = Some(action.clone());
    InputDisposition::Dispatch(command_for_action(&action))
}

/// Starts a colon or search command line while retaining its purpose separately from text.
fn enter_command_line(state: &mut VimState, kind: VimCommandLineKind) -> InputDisposition {
    state.pending.clear_incomplete();
    state.pending.command_line.clear();
    state.command_line_kind = Some(kind);
    state.mode = VimMode::Command;
    InputDisposition::Consumed
}

/// Handles bounded command text and dispatches only after Enter completes the buffer.
fn handle_command_line(
    state: &mut VimState,
    event: &InputEvent,
    stroke: &NormalizedStroke,
) -> InputDisposition {
    match (stroke.modifiers, stroke.key.as_str()) {
        (0, "enter") => {
            let text = std::mem::take(&mut state.pending.command_line);
            let action = match state
                .command_line_kind
                .take()
                .unwrap_or(VimCommandLineKind::Ex)
            {
                VimCommandLineKind::Ex => VimAction::ExCommand(text),
                VimCommandLineKind::SearchForward => VimAction::Search {
                    direction: VimSearchDirection::Forward,
                    query: text,
                },
                VimCommandLineKind::SearchBackward => VimAction::Search {
                    direction: VimSearchDirection::Backward,
                    query: text,
                },
            };
            finish_action(state, action)
        }
        (0, "backspace") => {
            state.pending.command_line.pop();
            InputDisposition::Consumed
        }
        _ => match command_text(event, stroke) {
            Some(text) => {
                if state.pending.command_line.len().saturating_add(text.len())
                    <= MAX_COMMAND_LINE_BYTES
                {
                    state.pending.command_line.push_str(&text);
                }
                InputDisposition::Consumed
            }
            None => InputDisposition::Continue,
        },
    }
}

/// Resolves a custom mapping before built-ins, retaining at most eight pending strokes.
fn resolve_mapping(state: &mut VimState, stroke: &str) -> MappingResult {
    let mode = state.mode;
    let mut sequence = state.pending.mapping_sequence.clone();
    let had_prefix = !sequence.is_empty();
    sequence.push(stroke.to_owned());
    if let Some(action) = state.keymap.exact(mode, &sequence) {
        let action = action.clone();
        state.pending.mapping_sequence.clear();
        state.pending.clear_incomplete();
        return MappingResult::Action(action);
    }
    if state.keymap.has_longer_prefix(mode, &sequence) {
        state.pending.mapping_sequence = sequence;
        return MappingResult::Pending;
    }
    if had_prefix {
        state.pending.clear_incomplete();
        let retry = vec![stroke.to_owned()];
        if let Some(action) = state.keymap.exact(mode, &retry) {
            return MappingResult::Action(action.clone());
        }
        if state.keymap.has_longer_prefix(mode, &retry) {
            state.pending.mapping_sequence = retry;
            return MappingResult::Pending;
        }
    } else {
        state.pending.mapping_sequence.clear();
    }
    MappingResult::NoMatch
}

/// Publishes a completed action as a typed host command and changes modal state when needed.
fn finish_action(state: &mut VimState, action: VimAction) -> InputDisposition {
    state.pending.clear_incomplete();
    match &action {
        VimAction::EnterInsert(_) => {
            state.mode = VimMode::Insert;
            state.command_line_kind = None;
            state.pending.command_line.clear();
        }
        VimAction::EnterVisual { linewise } => {
            state.mode = if *linewise {
                VimMode::VisualLine
            } else {
                VimMode::Visual
            };
        }
        VimAction::ExitVisual => state.mode = VimMode::Normal,
        VimAction::Operator {
            operator: VimOperator::Change,
            ..
        } => {
            state.mode = VimMode::Insert;
            state.command_line_kind = None;
            state.pending.command_line.clear();
        }
        VimAction::Operator {
            operator: VimOperator::Delete | VimOperator::Yank,
            ..
        } if state.mode != VimMode::Normal => state.mode = VimMode::Normal,
        VimAction::Search { .. } | VimAction::ExCommand(_) => {
            state.mode = VimMode::Normal;
            state.command_line_kind = None;
        }
        _ => {}
    }
    let command = command_for_action(&action);
    state.last_action = Some(action);
    InputDisposition::Dispatch(command)
}

/// Maps semantic actions to stable host command identifiers.
fn command_for_action(action: &VimAction) -> kode_core::services::CommandId {
    use kode_core::services::CommandId;

    match action {
        VimAction::Motion { .. } => CommandId::new("editor.vim.motion"),
        VimAction::Operator {
            operator: VimOperator::Delete,
            ..
        } => CommandId::new("editor.vim.delete"),
        VimAction::Operator {
            operator: VimOperator::Yank,
            ..
        } => CommandId::new("editor.vim.yank"),
        VimAction::Operator {
            operator: VimOperator::Change,
            ..
        } => CommandId::new("editor.vim.change"),
        VimAction::EnterInsert(_) => CommandId::new("editor.vim.insert"),
        VimAction::EnterVisual { .. } | VimAction::ExitVisual => {
            CommandId::new("editor.vim.visual")
        }
        VimAction::Undo => CommandId::new("editor.vim.undo"),
        VimAction::Redo => CommandId::new("editor.vim.redo"),
        VimAction::Repeat => CommandId::new("editor.vim.repeat"),
        VimAction::RepeatSearch { .. } | VimAction::Search { .. } => {
            CommandId::new("editor.vim.search")
        }
        VimAction::ExCommand(_) => CommandId::new("editor.vim.command"),
        VimAction::Command(command) => command.clone(),
    }
}

/// Identifies one operator key outside text input.
fn operator_for_key(key: &str) -> Option<VimOperator> {
    match key {
        "d" => Some(VimOperator::Delete),
        "y" => Some(VimOperator::Yank),
        "c" => Some(VimOperator::Change),
        _ => None,
    }
}

/// Maps a normalized key stroke to one supported Vim motion.
fn motion_for_stroke(stroke: &NormalizedStroke) -> Option<VimMotion> {
    if has_no_non_shift_modifiers(stroke) {
        match stroke.key.as_str() {
            "$" => return Some(VimMotion::LineEnd),
            "^" => return Some(VimMotion::FirstNonBlank),
            _ => {}
        }
    }
    if stroke.modifiers == 0 {
        return match stroke.key.as_str() {
            "h" => Some(VimMotion::Left),
            "j" => Some(VimMotion::Down),
            "k" => Some(VimMotion::Up),
            "l" => Some(VimMotion::Right),
            "w" => Some(VimMotion::WordForward),
            "b" => Some(VimMotion::WordBackward),
            "e" => Some(VimMotion::WordEnd),
            "0" => Some(VimMotion::LineStart),
            _ => None,
        };
    }
    if stroke.spelling == "shift+g" {
        Some(VimMotion::DocumentEnd)
    } else {
        None
    }
}

/// Checks whether Control, Alt, and Meta are absent while allowing shifted symbols.
fn has_no_non_shift_modifiers(stroke: &NormalizedStroke) -> bool {
    stroke.modifiers & (VIM_MODIFIER_CONTROL | VIM_MODIFIER_ALT | VIM_MODIFIER_META) == 0
}

/// Returns an Insert placement for the six canonical normal-mode entry keys.
fn insert_position(stroke: &str) -> Option<VimInsertPosition> {
    match stroke {
        "i" => Some(VimInsertPosition::BeforeCursor),
        "a" => Some(VimInsertPosition::AfterCursor),
        "shift+i" => Some(VimInsertPosition::LineStart),
        "shift+a" => Some(VimInsertPosition::LineEnd),
        "o" => Some(VimInsertPosition::OpenBelow),
        "shift+o" => Some(VimInsertPosition::OpenAbove),
        _ => None,
    }
}

/// Checks whether a key is one ASCII decimal digit.
fn is_count_digit(key: &str) -> bool {
    key.len() == 1 && key.as_bytes()[0].is_ascii_digit()
}

/// Distinguishes a mapping miss from a consumed prefix and a completed action.
enum MappingResult {
    /// No custom mapping matched this stroke.
    NoMatch,
    /// A custom mapping prefix is waiting for another stroke.
    Pending,
    /// A complete mapping overrides the built-in behavior.
    Action(VimAction),
}
