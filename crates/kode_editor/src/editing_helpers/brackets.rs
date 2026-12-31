// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded bracket matching that skips strings, raw strings, char literals, and comments.

/// Maximum byte window inspected when searching for a matching bracket.
const MAX_BRACKET_SCAN_BYTES: usize = 64 * 1024;
/// Maximum Unicode scalar count inspected when searching for a matching bracket.
const MAX_BRACKET_SCAN_CHARS: usize = 4_096;
/// Maximum extra bytes backed up to align a backward scan window to a line start.
const MAX_LINE_START_BACKTRACK_BYTES: usize = 512;

/// Finds the matching `()`, `[]`, or `{}` bracket pair adjacent to `caret_byte`.
///
/// Inspects the character immediately before `caret_byte` first and falls back to the
/// character at `caret_byte`. Returns `(open_byte, close_byte)` in ascending byte order.
/// Brackets inside strings, raw strings, char literals, or comments match only inside that
/// same trivia span and never pair with real code delimiters.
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

/// Attempts to match a bracket located at `anchor`, respecting enclosing trivia boundaries.
fn match_bracket_at(text: &str, anchor: usize, ch: char) -> Option<(usize, usize)> {
    let (open, close, is_open) = bracket_info(ch)?;
    if let Some((trivia_start, trivia_end)) = enclosing_trivia_span(text, anchor) {
        if is_open {
            let close_byte = find_close_raw(text, anchor, trivia_end, open, close)?;
            return Some((anchor, close_byte));
        }
        let open_byte = find_open_raw_backward(text, trivia_start, anchor, open)?;
        return Some((open_byte, anchor));
    }
    if is_open {
        let close_byte = find_close_from(text, anchor, open, close)?;
        Some((anchor, close_byte))
    } else {
        let open_byte = find_open_before(text, anchor, open)?;
        Some((open_byte, anchor))
    }
}

/// Returns the `(start, end)` span of a string/comment enclosing `anchor`, if any.
fn enclosing_trivia_span(text: &str, anchor: usize) -> Option<(usize, usize)> {
    let win_start = align_to_line_start(text, backward_window_start(text, anchor));
    let mut cursor = win_start;
    while cursor <= anchor && cursor < text.len() {
        if let Some(after_trivia) = skip_trivia_forward(text, cursor, text.len()) {
            if anchor >= cursor && anchor < after_trivia {
                return Some((cursor, after_trivia));
            }
            cursor = after_trivia;
            continue;
        }
        let ch = text[cursor..].chars().next()?;
        cursor += ch.len_utf8();
    }
    None
}

/// Bounded forward bracket scan skipping strings, raw strings, char literals, and comments.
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

/// Raw bounded forward scan confined to a single trivia span.
fn find_close_raw(
    text: &str,
    open_byte: usize,
    limit: usize,
    open_ch: char,
    close_ch: char,
) -> Option<usize> {
    let bounded_limit = limit.min(super::clamp_char_boundary(
        text,
        open_byte.saturating_add(MAX_BRACKET_SCAN_BYTES),
    ));
    let mut stack = vec![open_ch];
    let mut cursor = open_byte + open_ch.len_utf8();
    let mut scanned_chars = 0_usize;
    while cursor < bounded_limit && scanned_chars < MAX_BRACKET_SCAN_CHARS {
        let ch = text[cursor..bounded_limit].chars().next()?;
        cursor += ch.len_utf8();
        scanned_chars += 1;
        if let Some((pair_open, _, is_open)) = bracket_info(ch) {
            if is_open {
                stack.push(pair_open);
            } else if stack.pop() != Some(pair_open) {
                return None;
            } else if stack.is_empty() {
                return (ch == close_ch).then_some(cursor - ch.len_utf8());
            }
        }
    }
    None
}

/// Bounded backward bracket match that skips strings, raw strings, char literals, and comments.
fn find_open_before(text: &str, close_byte: usize, open_ch: char) -> Option<usize> {
    let win_start = align_to_line_start(text, backward_window_start(text, close_byte));
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut cursor = win_start;
    while cursor < close_byte {
        if let Some(after_trivia) = skip_trivia_forward(text, cursor, text.len()) {
            if after_trivia > close_byte {
                return find_open_raw_backward(text, cursor, close_byte, open_ch);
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

/// Backs up a scan start offset to the beginning of its line so `//` comments are not split.
fn align_to_line_start(text: &str, start: usize) -> usize {
    if start == 0 {
        return 0;
    }
    let floor = start.saturating_sub(MAX_LINE_START_BACKTRACK_BYTES);
    let bytes = text.as_bytes();
    let mut idx = start;
    while idx > floor {
        if bytes[idx - 1] == b'\n' {
            return idx;
        }
        idx -= 1;
    }
    start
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

/// Raw bounded backward scan confined to `[trivia_start, close_byte)`.
fn find_open_raw_backward(
    text: &str,
    trivia_start: usize,
    close_byte: usize,
    open_ch: char,
) -> Option<usize> {
    let floor = backward_window_start(text, close_byte).max(trivia_start);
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

/// Reports whether `byte` continues an ASCII identifier (preventing false raw-string prefixes).
const fn is_ascii_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Skips raw strings (`r"..."`, `r#"..."#`, `br"..."`, `br#"..."#`) without backslash escaping.
fn skip_raw_string_forward(text: &str, start: usize, limit: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if start > 0 && is_ascii_ident_byte(bytes[start - 1]) {
        return None;
    }
    let mut cursor = start;
    if bytes.get(cursor) == Some(&b'b') {
        cursor += 1;
    }
    if bytes.get(cursor) != Some(&b'r') {
        return None;
    }
    cursor += 1;
    let mut hashes = 0_usize;
    while cursor < limit && bytes[cursor] == b'#' {
        hashes += 1;
        cursor += 1;
    }
    if cursor >= limit || bytes[cursor] != b'"' {
        return None;
    }
    cursor += 1;
    while cursor < limit {
        if bytes[cursor] == b'"' {
            let mut matched = 0_usize;
            while matched < hashes && bytes.get(cursor + 1 + matched) == Some(&b'#') {
                matched += 1;
            }
            if matched == hashes {
                return Some((cursor + 1 + hashes).min(limit));
            }
        }
        cursor += 1;
    }
    Some(limit)
}

/// Skips `//` comments, `/* */` comments, raw strings, `"..."` strings, and closed char literals.
fn skip_trivia_forward(text: &str, start: usize, limit: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let first = *bytes.get(start)?;
    if (first == b'r' || first == b'b')
        && let Some(after_raw) = skip_raw_string_forward(text, start, limit)
    {
        return Some(after_raw);
    }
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
