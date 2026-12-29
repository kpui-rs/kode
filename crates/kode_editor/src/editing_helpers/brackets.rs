// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded bracket matching that skips strings, char literals, and comments.

/// Maximum byte window inspected when searching for a matching bracket.
const MAX_BRACKET_SCAN_BYTES: usize = 64 * 1024;
/// Maximum Unicode scalar count inspected when searching for a matching bracket.
const MAX_BRACKET_SCAN_CHARS: usize = 4_096;

/// Finds the matching `()`, `[]`, or `{}` bracket pair adjacent to `caret_byte`.
///
/// Inspects the character immediately before `caret_byte` first and falls back to the
/// character at `caret_byte`. Returns `(open_byte, close_byte)` in ascending byte order.
/// Scanning is bounded to at most 64 KiB and 4096 characters so large files stay responsive.
#[must_use]
pub fn find_matching_bracket(text: &str, caret_byte: usize) -> Option<(usize, usize)> {
    if text.is_empty() {
        return None;
    }
    let caret = super::clamp_char_boundary(text, caret_byte);
    if let Some(prev) = text[..caret].chars().next_back() {
        let anchor = caret - prev.len_utf8();
        if let Some(pair) = match_bracket_at(text, anchor, prev) {
            return Some(pair);
        }
    }
    let current = text[caret..].chars().next()?;
    match_bracket_at(text, caret, current)
}

/// Returns `(open, close, is_open)` for supported bracket pairs.
fn bracket_info(ch: char) -> Option<(char, char, bool)> {
    match ch {
        '(' => Some(('(', ')', true)),
        ')' => Some(('(', ')', false)),
        '[' => Some(('[', ']', true)),
        ']' => Some(('[', ']', false)),
        '{' => Some(('{', '}', true)),
        '}' => Some(('{', '}', false)),
        _ => None,
    }
}

/// Attempts to match a bracket located at `anchor`.
fn match_bracket_at(text: &str, anchor: usize, ch: char) -> Option<(usize, usize)> {
    let (open, close, is_open) = bracket_info(ch)?;
    if is_open {
        let close_byte = find_close_from(text, anchor, open, close)?;
        Some((anchor, close_byte))
    } else {
        let open_byte = find_open_before(text, anchor, open)?;
        Some((open_byte, anchor))
    }
}

/// Bounded forward bracket scan skipping double-quoted strings, char literals, and comments.
fn find_close_from(text: &str, open_byte: usize, open_ch: char, close_ch: char) -> Option<usize> {
    let limit = super::clamp_char_boundary(text, open_byte.saturating_add(MAX_BRACKET_SCAN_BYTES));
    let mut stack = vec![open_ch];
    let mut cursor = open_byte + open_ch.len_utf8();
    let mut scanned_chars = 0_usize;
    while cursor < limit && scanned_chars < MAX_BRACKET_SCAN_CHARS {
        if let Some(after_trivia) = skip_trivia_forward(text, cursor, limit) {
            scanned_chars =
                scanned_chars.saturating_add(text[cursor..after_trivia].chars().count());
            cursor = after_trivia;
            continue;
        }
        let ch = text[cursor..].chars().next()?;
        let next = cursor + ch.len_utf8();
        scanned_chars += 1;
        if let Some((pair_open, _, is_open)) = bracket_info(ch) {
            if is_open {
                stack.push(pair_open);
            } else if stack.pop() != Some(pair_open) {
                return None;
            } else if stack.is_empty() {
                return (ch == close_ch).then_some(cursor);
            }
        }
        cursor = next;
    }
    None
}

/// Bounded backward bracket match that stays symmetric for brackets inside trivia.
fn find_open_before(text: &str, close_byte: usize, open_ch: char) -> Option<usize> {
    let win_start = backward_window_start(text, close_byte);
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut cursor = win_start;
    while cursor < close_byte {
        if let Some(after_trivia) = skip_trivia_forward(text, cursor, text.len()) {
            if after_trivia > close_byte {
                return find_open_raw_backward(text, close_byte, open_ch);
            }
            cursor = after_trivia;
            continue;
        }
        let ch = text[cursor..].chars().next()?;
        if let Some((pair_open, _, is_open)) = bracket_info(ch) {
            if is_open {
                stack.push((pair_open, cursor));
            } else if stack.last().is_some_and(|(top, _)| *top == pair_open) {
                stack.pop();
            } else {
                stack.clear();
            }
        }
        cursor += ch.len_utf8();
    }
    let (matched_open, open_byte) = stack.pop()?;
    (matched_open == open_ch).then_some(open_byte)
}

/// Computes the earliest start byte within the byte and char budgets before `end`.
fn backward_window_start(text: &str, end: usize) -> usize {
    let byte_floor = super::clamp_char_boundary(text, end.saturating_sub(MAX_BRACKET_SCAN_BYTES));
    let mut cursor = end;
    let mut chars = 0_usize;
    while cursor > byte_floor && chars < MAX_BRACKET_SCAN_CHARS {
        let Some(ch) = text[..cursor].chars().next_back() else {
            break;
        };
        cursor -= ch.len_utf8();
        chars += 1;
    }
    cursor
}

/// Raw bounded backward scan used when the closing bracket itself sits inside trivia.
fn find_open_raw_backward(text: &str, close_byte: usize, open_ch: char) -> Option<usize> {
    let floor = backward_window_start(text, close_byte);
    let mut stack = vec![open_ch];
    let mut cursor = close_byte;
    while cursor > floor {
        let ch = text[..cursor].chars().next_back()?;
        cursor -= ch.len_utf8();
        if let Some((pair_open, _, is_open)) = bracket_info(ch) {
            if !is_open {
                stack.push(pair_open);
            } else if stack.pop() != Some(pair_open) {
                return None;
            } else if stack.is_empty() {
                return Some(cursor);
            }
        }
    }
    None
}

/// Skips `//` comments, `/* */` comments, `"..."` strings, and closed char literals.
fn skip_trivia_forward(text: &str, start: usize, limit: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let first = *bytes.get(start)?;
    if first == b'/' {
        match bytes.get(start + 1) {
            Some(b'/') => {
                let mut cursor = start + 2;
                while cursor < limit && bytes[cursor] != b'\n' {
                    cursor += 1;
                }
                return Some(cursor);
            }
            Some(b'*') => {
                let mut cursor = start + 2;
                while cursor + 1 < limit {
                    if bytes[cursor] == b'*' && bytes[cursor + 1] == b'/' {
                        return Some(cursor + 2);
                    }
                    cursor += 1;
                }
                return Some(limit);
            }
            _ => return None,
        }
    }
    if first == b'"' {
        let mut cursor = start + 1;
        while cursor < limit {
            let ch = text[cursor..limit].chars().next()?;
            cursor += ch.len_utf8();
            if ch == '\\' {
                if let Some(escaped) = text[cursor..limit].chars().next() {
                    cursor += escaped.len_utf8();
                }
            } else if ch == '"' {
                return Some(cursor);
            }
        }
        return Some(limit);
    }
    if first == b'\'' {
        let rest = text.get(start + 1..limit)?;
        let mut chars = rest.chars();
        let ch = chars.next()?;
        if ch == '\\' {
            let escaped = chars.next()?;
            if chars.next() == Some('\'') {
                let consumed = 1 + 1 + escaped.len_utf8() + 1;
                return Some(start + consumed);
            }
        } else if chars.next() == Some('\'') {
            return Some(start + 1 + ch.len_utf8() + 1);
        }
    }
    None
}
