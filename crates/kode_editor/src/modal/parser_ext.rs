// @author kongweiguang
#![deny(unsafe_code)]

//! Extended Vim prefix state transitions (text objects, Surround, marks, registers, macros, `f/t`).

use kode_core::services::{InputDisposition, InputEvent};

use super::input::NormalizedStroke;
use super::parser::{combined_count, finish_action};
use super::types::{
    PendingSubState, TextObjectScope, VimAction, VimMotion, VimOperator, VimState,
    VimTextObjectKind, VimTextObjectSpec,
};

/// Resolves one character completing a pending prefix (`f`, `i/a`, `"`, `m`, `'`, `q`, `@`, `ys/cs/ds`).
pub(super) fn handle_sub_state(
    state: &mut VimState,
    sub: PendingSubState,
    event: &InputEvent,
    stroke: &NormalizedStroke,
) -> InputDisposition {
    let ch = plain_char(event, stroke);
    match sub {
        PendingSubState::FindChar { forward, till } => {
            state.pending.sub = None;
            let Some(target) = ch else {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            };
            state.last_find = Some((target, forward, till));
            let motion = VimMotion::FindChar {
                ch: target,
                forward,
                till,
            };
            super::parser::apply_motion(state, motion)
        }
        PendingSubState::TextObject { scope } => {
            state.pending.sub = None;
            let Some(kind) = ch.and_then(text_object_kind) else {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            };
            let operator = state.pending.operator.unwrap_or(VimOperator::Delete);
            let count = combined_count(state.pending.operator_count, state.pending.count);
            finish_action(
                state,
                VimAction::TextObjectOperator {
                    operator,
                    spec: VimTextObjectSpec { scope, kind },
                    count,
                },
            )
        }
        PendingSubState::Register => {
            state.pending.sub = None;
            let Some(reg) = ch.filter(is_valid_register) else {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            };
            state.pending_register = reg;
            state.pending.display_seq = format!("\"{reg}");
            finish_action(state, VimAction::SelectRegister { name: reg })
        }
        PendingSubState::SetMark => {
            state.pending.sub = None;
            let Some(name) = ch.filter(|c| c.is_ascii_alphabetic()) else {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            };
            finish_action(state, VimAction::SetMark { name })
        }
        PendingSubState::JumpMark { linewise } => {
            state.pending.sub = None;
            let Some(name) = ch.filter(|c| c.is_ascii_alphabetic()) else {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            };
            finish_action(state, VimAction::JumpMark { name, linewise })
        }
        PendingSubState::RecordMacro => {
            state.pending.sub = None;
            let Some(reg) = ch.filter(|c| c.is_ascii_lowercase()) else {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            };
            state.recording_macro = Some(reg);
            state.macros.insert(reg, Vec::new());
            finish_action(state, VimAction::StartMacroRecord { register: reg })
        }
        PendingSubState::PlayMacro => handle_play_macro_sub(state, ch),
        surround @ (PendingSubState::SurroundAddObj { .. }
        | PendingSubState::SurroundAddChar { .. }
        | PendingSubState::SurroundChangeFrom
        | PendingSubState::SurroundChangeTo { .. }
        | PendingSubState::SurroundDelete) => handle_surround_sub(state, surround, ch),
    }
}

fn handle_play_macro_sub(state: &mut VimState, ch: Option<char>) -> InputDisposition {
    state.pending.sub = None;
    let Some(raw) = ch else {
        state.pending.clear_incomplete();
        return InputDisposition::Continue;
    };
    let reg = if raw == '@' {
        match state.last_macro {
            Some(last) => last,
            None => {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            }
        }
    } else if raw.is_ascii_lowercase() {
        raw
    } else {
        state.pending.clear_incomplete();
        return InputDisposition::Continue;
    };
    state.last_macro = Some(reg);
    let count = state.pending.count.take().unwrap_or(1);
    finish_action(state, VimAction::PlayMacro { register: reg, count })
}

fn handle_surround_sub(
    state: &mut VimState,
    sub: PendingSubState,
    ch: Option<char>,
) -> InputDisposition {
    let Some(c) = ch else {
        state.pending.clear_incomplete();
        return InputDisposition::Continue;
    };
    match sub {
        PendingSubState::SurroundAddObj { scope } => {
            if scope.is_none()
                && let Some(next_scope) = match c {
                    'i' => Some(TextObjectScope::Inner),
                    'a' => Some(TextObjectScope::Around),
                    _ => None,
                }
            {
                state.pending.sub = Some(PendingSubState::SurroundAddObj {
                    scope: Some(next_scope),
                });
                state.pending.display_seq.push(c);
                return InputDisposition::Pending;
            }
            let Some(kind) = text_object_kind(c) else {
                state.pending.clear_incomplete();
                return InputDisposition::Continue;
            };
            let spec = VimTextObjectSpec {
                scope: scope.unwrap_or(TextObjectScope::Inner),
                kind,
            };
            state.pending.sub = Some(PendingSubState::SurroundAddChar { spec });
            state.pending.display_seq.push(c);
            InputDisposition::Pending
        }
        PendingSubState::SurroundAddChar { spec } => {
            finish_action(state, VimAction::SurroundAdd { spec, ch: c })
        }
        PendingSubState::SurroundChangeFrom => {
            state.pending.sub = Some(PendingSubState::SurroundChangeTo { from: c });
            state.pending.display_seq.push(c);
            InputDisposition::Pending
        }
        PendingSubState::SurroundChangeTo { from } => {
            finish_action(state, VimAction::SurroundChange { from, to: c })
        }
        PendingSubState::SurroundDelete => finish_action(state, VimAction::SurroundDelete { ch: c }),
        _ => InputDisposition::Continue,
    }
}

/// Handles `g`-prefixed motions and operators (`gg`, `gu`, `gU`, `gc`).
pub(super) fn handle_g_prefix(
    state: &mut VimState,
    stroke: &NormalizedStroke,
    event: &InputEvent,
) -> InputDisposition {
    state.pending.awaiting_g = false;
    match stroke.spelling.as_str() {
        "g" => super::parser::apply_motion(state, VimMotion::DocumentStart),
        "u" => super::parser::apply_operator_key(state, VimOperator::Lowercase),
        "shift+u" => super::parser::apply_operator_key(state, VimOperator::Uppercase),
        "c" => super::parser::apply_operator_key(state, VimOperator::ToggleComment),
        _ => {
            state.pending.clear_incomplete();
            super::parser::handle_modal_key_entry(state, stroke, event)
        }
    }
}

/// Maps extended single-key triggers (`f/F/t/T`, `i/a` objects, `"`, `m`, `'`, `q`, `@`, `s`, `x`, `p`).
pub(super) fn try_extended_normal_key(
    state: &mut VimState,
    stroke: &NormalizedStroke,
) -> Option<InputDisposition> {
    // When an operator is already pending, `i`/`a` start text objects and `s` starts `ys/cs/ds`.
    if let Some(op) = state.pending.operator {
        if stroke.modifiers == 0 && stroke.key == "i" {
            state.pending.sub = Some(PendingSubState::TextObject {
                scope: TextObjectScope::Inner,
            });
            state.pending.display_seq.push('i');
            return Some(InputDisposition::Pending);
        }
        if stroke.modifiers == 0 && stroke.key == "a" {
            state.pending.sub = Some(PendingSubState::TextObject {
                scope: TextObjectScope::Around,
            });
            state.pending.display_seq.push('a');
            return Some(InputDisposition::Pending);
        }
        if stroke.modifiers == 0 && stroke.key == "s" {
            match op {
                VimOperator::Yank => {
                    state.pending.operator = None;
                    state.pending.sub = Some(PendingSubState::SurroundAddObj { scope: None });
                    state.pending.display_seq = "ys".to_owned();
                    return Some(InputDisposition::Pending);
                }
                VimOperator::Change => {
                    state.pending.operator = None;
                    state.pending.sub = Some(PendingSubState::SurroundChangeFrom);
                    state.pending.display_seq = "cs".to_owned();
                    return Some(InputDisposition::Pending);
                }
                VimOperator::Delete => {
                    state.pending.operator = None;
                    state.pending.sub = Some(PendingSubState::SurroundDelete);
                    state.pending.display_seq = "ds".to_owned();
                    return Some(InputDisposition::Pending);
                }
                _ => {}
            }
        }
    }
    match stroke.spelling.as_str() {
        "f" => Some(start_sub(state, PendingSubState::FindChar { forward: true, till: false }, "f")),
        "shift+f" => Some(start_sub(state, PendingSubState::FindChar { forward: false, till: false }, "F")),
        "t" => Some(start_sub(state, PendingSubState::FindChar { forward: true, till: true }, "t")),
        "shift+t" => Some(start_sub(state, PendingSubState::FindChar { forward: false, till: true }, "T")),
        ";" => Some(super::parser::apply_motion(state, VimMotion::RepeatFind { reverse: false })),
        "," => Some(super::parser::apply_motion(state, VimMotion::RepeatFind { reverse: true })),
        "\"" | "shift+\"" => Some(start_sub(state, PendingSubState::Register, "\"")),
        "m" => Some(start_sub(state, PendingSubState::SetMark, "m")),
        "'" => Some(start_sub(state, PendingSubState::JumpMark { linewise: true }, "'")),
        "`" => Some(start_sub(state, PendingSubState::JumpMark { linewise: false }, "`")),
        "q" => {
            if state.recording_macro.take().is_some() {
                Some(finish_action(state, VimAction::StopMacroRecord))
            } else {
                Some(start_sub(state, PendingSubState::RecordMacro, "q"))
            }
        }
        "@" | "shift+@" => Some(start_sub(state, PendingSubState::PlayMacro, "@")),
        "x" => {
            let count = state.pending.count.take().unwrap_or(1);
            Some(finish_action(state, VimAction::DeleteChar { count, before: false }))
        }
        "shift+x" => {
            let count = state.pending.count.take().unwrap_or(1);
            Some(finish_action(state, VimAction::DeleteChar { count, before: true }))
        }
        "p" => {
            let reg = state.pending_register;
            state.pending_register = '"';
            Some(finish_action(state, VimAction::Paste { register: reg, before: false }))
        }
        "shift+p" => {
            let reg = state.pending_register;
            state.pending_register = '"';
            Some(finish_action(state, VimAction::Paste { register: reg, before: true }))
        }
        _ => None,
    }
}

fn start_sub(state: &mut VimState, sub: PendingSubState, label: &str) -> InputDisposition {
    state.pending.sub = Some(sub);
    state.pending.display_seq.push_str(label);
    InputDisposition::Pending
}

fn plain_char(event: &InputEvent, stroke: &NormalizedStroke) -> Option<char> {
    if stroke.modifiers & (super::types::VIM_MODIFIER_CONTROL | super::types::VIM_MODIFIER_ALT | super::types::VIM_MODIFIER_META) != 0 {
        return None;
    }
    let mut chars = event.key.chars();
    let ch = chars.next()?;
    if chars.next().is_some() || ch.is_control() {
        return None;
    }
    Some(ch)
}

fn text_object_kind(ch: char) -> Option<VimTextObjectKind> {
    match ch {
        'w' => Some(VimTextObjectKind::Word),
        'W' => Some(VimTextObjectKind::BigWord),
        '"' => Some(VimTextObjectKind::DoubleQuote),
        '\'' => Some(VimTextObjectKind::SingleQuote),
        '(' | ')' | 'b' => Some(VimTextObjectKind::Paren),
        '{' | '}' | 'B' => Some(VimTextObjectKind::Brace),
        '[' | ']' => Some(VimTextObjectKind::Bracket),
        't' => Some(VimTextObjectKind::Tag),
        _ => None,
    }
}

fn is_valid_register(ch: &char) -> bool {
    ch.is_ascii_lowercase() || matches!(ch, '"' | '+' | '*')
}

/// Maps a semantic Vim action to a stable host command identifier.
pub(super) fn command_for_action(action: &VimAction) -> kode_core::services::CommandId {
    use kode_core::services::CommandId;
    match action {
        VimAction::Motion { .. } | VimAction::JumpMark { .. } => CommandId::new("editor.vim.motion"),
        VimAction::Operator { operator: VimOperator::Delete, .. }
        | VimAction::TextObjectOperator { operator: VimOperator::Delete, .. }
        | VimAction::DeleteChar { .. } => CommandId::new("editor.vim.delete"),
        VimAction::Operator { operator: VimOperator::Yank, .. }
        | VimAction::TextObjectOperator { operator: VimOperator::Yank, .. } => {
            CommandId::new("editor.vim.yank")
        }
        VimAction::Operator { operator: VimOperator::Change, .. }
        | VimAction::TextObjectOperator { operator: VimOperator::Change, .. } => {
            CommandId::new("editor.vim.change")
        }
        VimAction::Operator { .. } | VimAction::TextObjectOperator { .. } => {
            CommandId::new("editor.vim.operator")
        }
        VimAction::SurroundAdd { .. }
        | VimAction::SurroundChange { .. }
        | VimAction::SurroundDelete { .. } => CommandId::new("editor.vim.surround"),
        VimAction::EnterInsert(_) => CommandId::new("editor.vim.insert"),
        VimAction::EnterVisual { .. } | VimAction::EnterVisualBlock | VimAction::ExitVisual => {
            CommandId::new("editor.vim.visual")
        }
        VimAction::Undo => CommandId::new("editor.vim.undo"),
        VimAction::Redo => CommandId::new("editor.vim.redo"),
        VimAction::Repeat => CommandId::new("editor.vim.repeat"),
        VimAction::Paste { .. } => CommandId::new("editor.vim.paste"),
        VimAction::SelectRegister { .. } => CommandId::new("editor.vim.register"),
        VimAction::SetMark { .. } => CommandId::new("editor.vim.mark"),
        VimAction::StartMacroRecord { .. }
        | VimAction::StopMacroRecord
        | VimAction::PlayMacro { .. } => CommandId::new("editor.vim.macro"),
        VimAction::RepeatSearch { .. } | VimAction::Search { .. } => {
            CommandId::new("editor.vim.search")
        }
        VimAction::ExCommand(_) => CommandId::new("editor.vim.command"),
        VimAction::Command(command) => command.clone(),
    }
}

pub(super) fn operator_for_stroke(stroke: &NormalizedStroke) -> Option<VimOperator> {
    match stroke.spelling.as_str() {
        "d" => Some(VimOperator::Delete),
        "y" => Some(VimOperator::Yank),
        "c" => Some(VimOperator::Change),
        ">" | "shift+>" => Some(VimOperator::Indent),
        "<" | "shift+<" => Some(VimOperator::Outdent),
        "=" => Some(VimOperator::Format),
        _ => None,
    }
}

pub(super) fn operator_char(operator: VimOperator) -> char {
    match operator {
        VimOperator::Delete => 'd',
        VimOperator::Yank => 'y',
        VimOperator::Change => 'c',
        VimOperator::Indent => '>',
        VimOperator::Outdent => '<',
        VimOperator::Format => '=',
        VimOperator::Lowercase => 'u',
        VimOperator::Uppercase => 'U',
        VimOperator::ToggleComment => 'c',
    }
}

pub(super) fn motion_for_stroke(stroke: &NormalizedStroke) -> Option<VimMotion> {
    let no_non_shift = stroke.modifiers
        & (super::types::VIM_MODIFIER_CONTROL
            | super::types::VIM_MODIFIER_ALT
            | super::types::VIM_MODIFIER_META)
        == 0;
    if no_non_shift {
        match stroke.key.as_str() {
            "$" => return Some(VimMotion::LineEnd),
            "^" => return Some(VimMotion::FirstNonBlank),
            "%" => return Some(VimMotion::MatchBracket),
            _ => {}
        }
    }
    match stroke.spelling.as_str() {
        "h" => Some(VimMotion::Left),
        "j" => Some(VimMotion::Down),
        "k" => Some(VimMotion::Up),
        "l" => Some(VimMotion::Right),
        "w" => Some(VimMotion::WordForward),
        "b" => Some(VimMotion::WordBackward),
        "e" => Some(VimMotion::WordEnd),
        "shift+w" => Some(VimMotion::BigWordForward),
        "shift+b" => Some(VimMotion::BigWordBackward),
        "shift+e" => Some(VimMotion::BigWordEnd),
        "0" => Some(VimMotion::LineStart),
        "shift+g" => Some(VimMotion::DocumentEnd),
        "ctrl+d" => Some(VimMotion::HalfPageDown),
        "ctrl+u" => Some(VimMotion::HalfPageUp),
        "ctrl+f" => Some(VimMotion::PageDown),
        "ctrl+b" => Some(VimMotion::PageUp),
        _ => None,
    }
}

pub(super) fn insert_position(stroke: &str) -> Option<super::types::VimInsertPosition> {
    use super::types::VimInsertPosition;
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
