// @author kongweiguang
#![deny(unsafe_code)]

//! Normalized key parsing and bounded Vim command composition.

use kode_core::services::{InputDisposition, InputEvent};

use super::input::{
    MAX_COMMAND_LINE_BYTES, NormalizedStroke, command_text, is_ime_event, normalize_event,
};
use super::parser_ext::{
    command_for_action, handle_g_prefix, handle_sub_state, insert_position, motion_for_stroke,
    operator_char, operator_for_stroke, try_extended_normal_key,
};
use super::types::{
    MAX_VIM_COUNT, VimAction, VimCommandLineKind, VimMode, VimMotion, VimOperator,
    VimSearchDirection, VimState,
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
    let is_escape = stroke.key == "escape" || stroke.spelling == "ctrl+[";
    if is_escape {
        state.mode = VimMode::Normal;
        state.pending = Default::default();
        state.command_line_kind = None;
        return InputDisposition::Consumed;
    }
    if !state.handle_keys.should_vim_handle(state.mode, event) {
        return InputDisposition::Continue;
    }
    // Capture macro events while recording (excluding the stopping `q` stroke).
    if let Some(reg) = state.recording_macro
        && !(state.mode == VimMode::Normal
            && state.pending.sub.is_none()
            && stroke.spelling == "q")
    {
        state.macros.entry(reg).or_default().push(event.clone());
    }
    match resolve_mapping(state, &stroke.spelling) {
        MappingResult::Action(action) => return finish_action(state, action),
        MappingResult::Pending => return InputDisposition::Pending,
        MappingResult::NoMatch => {}
    }
    match state.mode {
        VimMode::Insert => InputDisposition::Continue,
        VimMode::Command => handle_command_line(state, event, &stroke),
        VimMode::Normal | VimMode::Visual | VimMode::VisualLine | VimMode::VisualBlock => {
            handle_modal_key_entry(state, &stroke, event)
        }
    }
}

/// Entry shim allowing `parser_ext` to retry unhandled keys after clearing `g`.
pub(super) fn handle_modal_key_entry(
    state: &mut VimState,
    stroke: &NormalizedStroke,
    event: &InputEvent,
) -> InputDisposition {
    handle_modal_key(state, stroke, event)
}

/// Applies one key in a modal mode, resetting failed prefixes before retrying that key.
fn handle_modal_key(
    state: &mut VimState,
    stroke: &NormalizedStroke,
    event: &InputEvent,
) -> InputDisposition {
    if let Some(sub) = state.pending.sub {
        return handle_sub_state(state, sub, event, stroke);
    }
    if state.pending.awaiting_g {
        return handle_g_prefix(state, stroke, event);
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
            state.pending.display_seq.push(char::from(b'0' + digit));
            return InputDisposition::Pending;
        }
    }
    if let Some(result) = try_extended_normal_key(state, stroke) {
        return result;
    }
    if has_no_non_shift_modifiers(stroke)
        && let Some(operator) = operator_for_stroke(stroke)
    {
        return apply_operator_key(state, operator);
    }
    if stroke.modifiers == 0 && stroke.key == "g" {
        state.pending.awaiting_g = true;
        state.pending.display_seq.push('g');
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
    if stroke.spelling == "ctrl+v" {
        return toggle_visual_block(state);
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
        return handle_modal_key(state, stroke, event);
    }
    InputDisposition::Continue
}

/// Captures an operator or resolves repeated operators as linewise actions.
pub(super) fn apply_operator_key(state: &mut VimState, operator: VimOperator) -> InputDisposition {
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
    state.pending.display_seq.push(operator_char(operator));
    InputDisposition::Pending
}

/// Applies a motion directly or completes an operator-motion pair.
pub(super) fn apply_motion(state: &mut VimState, motion: VimMotion) -> InputDisposition {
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
pub(super) fn combined_count(operator_count: Option<u32>, motion_count: Option<u32>) -> u32 {
    operator_count
        .unwrap_or(1)
        .saturating_mul(motion_count.unwrap_or(1))
        .min(MAX_VIM_COUNT)
}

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

fn toggle_visual_block(state: &mut VimState) -> InputDisposition {
    let mode = if state.mode == VimMode::VisualBlock {
        VimMode::Normal
    } else {
        VimMode::VisualBlock
    };
    state.mode = mode;
    state.pending.clear_incomplete();
    let action = if mode == VimMode::Normal {
        VimAction::ExitVisual
    } else {
        VimAction::EnterVisualBlock
    };
    state.last_action = Some(action.clone());
    InputDisposition::Dispatch(command_for_action(&action))
}

fn enter_command_line(state: &mut VimState, kind: VimCommandLineKind) -> InputDisposition {
    state.pending.clear_incomplete();
    state.pending.command_line.clear();
    state.command_line_kind = Some(kind);
    state.mode = VimMode::Command;
    InputDisposition::Consumed
}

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

pub(super) fn finish_action(state: &mut VimState, action: VimAction) -> InputDisposition {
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
        VimAction::EnterVisualBlock => state.mode = VimMode::VisualBlock,
        VimAction::ExitVisual => state.mode = VimMode::Normal,
        VimAction::Operator {
            operator: VimOperator::Change,
            ..
        }
        | VimAction::TextObjectOperator {
            operator: VimOperator::Change,
            ..
        } => {
            state.mode = VimMode::Insert;
            state.command_line_kind = None;
            state.pending.command_line.clear();
        }
        VimAction::Operator { .. } | VimAction::TextObjectOperator { .. }
            if state.mode != VimMode::Normal =>
        {
            state.mode = VimMode::Normal;
        }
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

fn has_no_non_shift_modifiers(stroke: &NormalizedStroke) -> bool {
    stroke.modifiers
        & (super::types::VIM_MODIFIER_CONTROL
            | super::types::VIM_MODIFIER_ALT
            | super::types::VIM_MODIFIER_META)
        == 0
}

fn is_count_digit(key: &str) -> bool {
    key.len() == 1 && key.as_bytes()[0].is_ascii_digit()
}

enum MappingResult {
    NoMatch,
    Pending,
    Action(VimAction),
}
