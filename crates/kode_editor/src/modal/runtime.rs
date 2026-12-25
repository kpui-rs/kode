// @author kongweiguang
#![deny(unsafe_code)]

//! Runtime Vim state, text-object pairing, Surround edits, Visual-Block edits, and safe macro replay.

use std::collections::BTreeMap;

use kode_core::services::InputEvent;

use super::handle_keys::VimHandleKeys;
use super::types::{
    MAX_MACRO_DEPTH, TextObjectScope, VimAction, VimDocPos, VimMode, VimOperator,
    VimTextObjectKind, VimTextObjectSpec,
};

/// Error returned when a Vim macro cannot be replayed safely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimMacroError {
    /// Target register has no recorded events.
    EmptyRegister(char),
    /// Macro expansion exceeded [`MAX_MACRO_DEPTH`] (e.g. recursive `qa@aq`).
    DepthExceeded,
}

/// Complete host-facing Vim runtime state matching the Wave F blueprint model.
#[derive(Clone, Debug)]
pub struct VimRuntimeState {
    pub mode: VimMode,
    pub pending_count: Option<u32>,
    pub pending_operator: Option<VimOperator>,
    pub pending_register: char,
    pub registers: BTreeMap<char, String>,
    pub marks: BTreeMap<char, VimDocPos>,
    pub macros: BTreeMap<char, Vec<InputEvent>>,
    pub recording_macro: Option<char>,
    pub macro_depth: usize,
    pub ex_buffer: String,
    pub last_search: Option<(String, bool)>,
    pub visual_anchor: Option<VimDocPos>,
    pub handle_keys: VimHandleKeys,
}

impl Default for VimRuntimeState {
    fn default() -> Self {
        Self {
            mode: VimMode::Normal,
            pending_count: None,
            pending_operator: None,
            pending_register: '"',
            registers: BTreeMap::new(),
            marks: BTreeMap::new(),
            macros: BTreeMap::new(),
            recording_macro: None,
            macro_depth: 0,
            ex_buffer: String::new(),
            last_search: None,
            visual_anchor: None,
            handle_keys: VimHandleKeys::default(),
        }
    }
}

/// Computes the exact byte range `(start, end)` for a Vim text object around `cursor_byte`.
#[must_use]
pub fn find_text_object_range(
    text: &str,
    cursor_byte: usize,
    spec: VimTextObjectSpec,
) -> Option<(usize, usize)> {
    let cursor = clamp_char_boundary(text, cursor_byte);
    match spec.kind {
        VimTextObjectKind::Word => word_object_range(text, cursor, spec.scope, false),
        VimTextObjectKind::BigWord => word_object_range(text, cursor, spec.scope, true),
        VimTextObjectKind::DoubleQuote => quote_object_range(text, cursor, '"', spec.scope),
        VimTextObjectKind::SingleQuote => quote_object_range(text, cursor, '\'', spec.scope),
        VimTextObjectKind::Paren => nested_pair_range(text, cursor, '(', ')', spec.scope),
        VimTextObjectKind::Brace => nested_pair_range(text, cursor, '{', '}', spec.scope),
        VimTextObjectKind::Bracket => nested_pair_range(text, cursor, '[', ']', spec.scope),
        VimTextObjectKind::Tag => tag_object_range(text, cursor, spec.scope),
    }
}

/// Wraps the selected text object with matching delimiters (`ys<obj><ch>`).
#[must_use]
pub fn apply_surround_add(
    text: &str,
    cursor_byte: usize,
    spec: VimTextObjectSpec,
    delimiter: char,
) -> Option<String> {
    let (start, end) = find_text_object_range(text, cursor_byte, spec)?;
    let (open, close) = surround_pair(delimiter);
    let mut out = String::with_capacity(text.len() + 2);
    out.push_str(&text[..start]);
    out.push(open);
    out.push_str(&text[start..end]);
    out.push(close);
    out.push_str(&text[end..]);
    Some(out)
}

/// Replaces the enclosing `from` delimiter pair with `to` (`cs<from><to>`).
#[must_use]
pub fn apply_surround_change(text: &str, cursor_byte: usize, from: char, to: char) -> Option<String> {
    let kind = text_object_for_delimiter(from)?;
    let (outer_start, outer_end) = find_text_object_range(
        text,
        cursor_byte,
        VimTextObjectSpec {
            scope: TextObjectScope::Around,
            kind,
        },
    )?;
    let (inner_start, inner_end) = find_text_object_range(
        text,
        cursor_byte,
        VimTextObjectSpec {
            scope: TextObjectScope::Inner,
            kind,
        },
    )?;
    let (open, close) = surround_pair(to);
    let mut out = String::with_capacity(text.len() + 2);
    out.push_str(&text[..outer_start]);
    out.push(open);
    out.push_str(&text[inner_start..inner_end]);
    out.push(close);
    out.push_str(&text[outer_end..]);
    Some(out)
}

/// Removes the enclosing delimiter pair around `cursor_byte` (`ds<ch>`).
#[must_use]
pub fn apply_surround_delete(text: &str, cursor_byte: usize, ch: char) -> Option<String> {
    let kind = text_object_for_delimiter(ch)?;
    let (outer_start, outer_end) = find_text_object_range(
        text,
        cursor_byte,
        VimTextObjectSpec {
            scope: TextObjectScope::Around,
            kind,
        },
    )?;
    let (inner_start, inner_end) = find_text_object_range(
        text,
        cursor_byte,
        VimTextObjectSpec {
            scope: TextObjectScope::Inner,
            kind,
        },
    )?;
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..outer_start]);
    out.push_str(&text[inner_start..inner_end]);
    out.push_str(&text[outer_end..]);
    Some(out)
}

/// Inserts `insert_text` at column `start.col` on every line spanned by `start.line..=end.line`.
#[must_use]
pub fn apply_visual_block_insert(
    text: &str,
    start: VimDocPos,
    end: VimDocPos,
    insert_text: &str,
) -> String {
    let lo_line = start.line.min(end.line);
    let hi_line = start.line.max(end.line);
    let col = start.col.min(end.col);
    let has_trailing_nl = text.ends_with('\n');
    let mut out = Vec::new();
    for (idx, line) in text.split('\n').enumerate() {
        if idx >= lo_line && idx <= hi_line {
            let byte_idx = char_col_to_byte(line, col);
            let mut next = String::with_capacity(line.len() + insert_text.len());
            next.push_str(&line[..byte_idx]);
            next.push_str(insert_text);
            next.push_str(&line[byte_idx..]);
            out.push(next);
        } else {
            out.push(line.to_owned());
        }
    }
    let mut joined = out.join("\n");
    if has_trailing_nl && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// Deletes columns `lo_col..=hi_col` across every line in `lo_line..=hi_line`.
#[must_use]
pub fn apply_visual_block_delete(text: &str, start: VimDocPos, end: VimDocPos) -> String {
    let lo_line = start.line.min(end.line);
    let hi_line = start.line.max(end.line);
    let lo_col = start.col.min(end.col);
    let hi_col = start.col.max(end.col);
    let has_trailing_nl = text.ends_with('\n');
    let mut out = Vec::new();
    for (idx, line) in text.split('\n').enumerate() {
        if idx >= lo_line && idx <= hi_line {
            let b_start = char_col_to_byte(line, lo_col);
            let b_end = char_col_to_byte(line, hi_col.saturating_add(1));
            let mut next = String::with_capacity(line.len());
            next.push_str(&line[..b_start]);
            next.push_str(&line[b_end..]);
            out.push(next);
        } else {
            out.push(line.to_owned());
        }
    }
    let mut joined = out.join("\n");
    if has_trailing_nl && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// Replays a macro register strictly bounded by [`MAX_MACRO_DEPTH`] (`16`) to prevent loops.
pub(super) fn play_macro_events(
    register: char,
    count: u32,
    depth: usize,
    lookup: &dyn Fn(char) -> Option<Vec<InputEvent>>,
    step: &mut dyn FnMut(&InputEvent) -> Option<VimAction>,
) -> Result<Vec<VimAction>, VimMacroError> {
    if depth >= MAX_MACRO_DEPTH {
        return Err(VimMacroError::DepthExceeded);
    }
    let events = lookup(register).ok_or(VimMacroError::EmptyRegister(register))?;
    let mut actions = Vec::new();
    for _ in 0..count.max(1) {
        for ev in &events {
            if let Some(action) = step(ev) {
                if let VimAction::PlayMacro {
                    register: nested_reg,
                    count: nested_count,
                } = action
                {
                    let nested =
                        play_macro_events(nested_reg, nested_count, depth + 1, lookup, step)?;
                    actions.extend(nested);
                } else {
                    actions.push(action);
                }
            }
        }
    }
    Ok(actions)
}

fn surround_pair(ch: char) -> (char, char) {
    match ch {
        '(' | ')' => ('(', ')'),
        '{' | '}' => ('{', '}'),
        '[' | ']' => ('[', ']'),
        '<' | '>' => ('<', '>'),
        other => (other, other),
    }
}

fn text_object_for_delimiter(ch: char) -> Option<VimTextObjectKind> {
    match ch {
        '"' => Some(VimTextObjectKind::DoubleQuote),
        '\'' => Some(VimTextObjectKind::SingleQuote),
        '(' | ')' => Some(VimTextObjectKind::Paren),
        '{' | '}' => Some(VimTextObjectKind::Brace),
        '[' | ']' => Some(VimTextObjectKind::Bracket),
        't' => Some(VimTextObjectKind::Tag),
        _ => None,
    }
}

fn clamp_char_boundary(text: &str, byte_idx: usize) -> usize {
    let mut idx = byte_idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn char_col_to_byte(line: &str, col: usize) -> usize {
    line.char_indices()
        .nth(col)
        .map_or(line.len(), |(byte_idx, _)| byte_idx)
}

fn is_word_char(ch: char, big_word: bool) -> bool {
    if big_word {
        !ch.is_whitespace()
    } else {
        ch.is_alphanumeric() || ch == '_'
    }
}

fn word_object_range(
    text: &str,
    cursor: usize,
    scope: TextObjectScope,
    big_word: bool,
) -> Option<(usize, usize)> {
    let rest = text.get(cursor..)?;
    let cur_ch = rest.chars().next()?;
    let target_is_word = is_word_char(cur_ch, big_word);
    let mut start = cursor;
    for (idx, ch) in text[..cursor].char_indices().rev() {
        if is_word_char(ch, big_word) == target_is_word && !ch.is_whitespace() {
            start = idx;
        } else {
            break;
        }
    }
    let mut end = cursor + cur_ch.len_utf8();
    for (rel, ch) in text[end..].char_indices() {
        if is_word_char(ch, big_word) == target_is_word && !ch.is_whitespace() {
            end = cursor + cur_ch.len_utf8() + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    if scope == TextObjectScope::Around {
        let mut ws_end = end;
        for (rel, ch) in text[end..].char_indices() {
            if ch.is_whitespace() && ch != '\n' {
                ws_end = end + rel + ch.len_utf8();
            } else {
                break;
            }
        }
        end = ws_end;
    }
    Some((start, end))
}

fn quote_object_range(
    text: &str,
    cursor: usize,
    quote: char,
    scope: TextObjectScope,
) -> Option<(usize, usize)> {
    let line_start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[cursor..].find('\n').map_or(text.len(), |i| cursor + i);
    let line = &text[line_start..line_end];
    let rel_cursor = cursor - line_start;
    let positions: Vec<usize> = line
        .char_indices()
        .filter_map(|(i, c)| (c == quote).then_some(i))
        .collect();
    for pair in positions.chunks_exact(2) {
        let (open, close) = (pair[0], pair[1]);
        if rel_cursor >= open && rel_cursor <= close {
            return Some(match scope {
                TextObjectScope::Inner => (line_start + open + 1, line_start + close),
                TextObjectScope::Around => (line_start + open, line_start + close + 1),
            });
        }
    }
    None
}

fn nested_pair_range(
    text: &str,
    cursor: usize,
    open: char,
    close: char,
    scope: TextObjectScope,
) -> Option<(usize, usize)> {
    // Walk backward counting nesting depth to find the innermost enclosing open delimiter.
    let mut depth = 0_usize;
    let mut open_idx = None;
    for (idx, ch) in text[..=cursor.min(text.len().saturating_sub(1))]
        .char_indices()
        .rev()
    {
        if idx == cursor && ch == open {
            open_idx = Some(idx);
            break;
        }
        if idx < cursor && ch == close {
            depth += 1;
        } else if ch == open {
            if depth == 0 {
                open_idx = Some(idx);
                break;
            }
            depth -= 1;
        }
    }
    let open_pos = open_idx?;
    let mut fwd_depth = 0_usize;
    for (rel, ch) in text[open_pos + open.len_utf8()..].char_indices() {
        let abs = open_pos + open.len_utf8() + rel;
        if ch == open {
            fwd_depth += 1;
        } else if ch == close {
            if fwd_depth == 0 {
                return Some(match scope {
                    TextObjectScope::Inner => (open_pos + open.len_utf8(), abs),
                    TextObjectScope::Around => (open_pos, abs + close.len_utf8()),
                });
            }
            fwd_depth -= 1;
        }
    }
    None
}

fn tag_object_range(text: &str, cursor: usize, scope: TextObjectScope) -> Option<(usize, usize)> {
    let open_start = text[..=cursor.min(text.len().saturating_sub(1))].rfind('<')?;
    if text[open_start..].starts_with("</") {
        return None;
    }
    let open_gt = text[open_start..].find('>')? + open_start;
    let inner_start = open_gt + 1;
    let header = text[open_start + 1..open_gt].trim();
    let tag_name = header.split_whitespace().next()?;
    if tag_name.is_empty() {
        return None;
    }
    let close_needle = format!("</{tag_name}>");
    let inner_end = text[inner_start..].find(&close_needle)? + inner_start;
    let outer_end = inner_end + close_needle.len();
    Some(match scope {
        TextObjectScope::Inner => (inner_start, inner_end),
        TextObjectScope::Around => (open_start, outer_end),
    })
}
