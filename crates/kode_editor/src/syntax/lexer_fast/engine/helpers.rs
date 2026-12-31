// @author kongweiguang

//! Stateful delimiter and token-boundary helpers for the fast lexer.

use super::super::language::Language;
use super::{AUX_SHIFT, MODE_RAW, MODE_STRING, MODE_TRIPLE};
use crate::{HighlightSpan, TOKEN_STRING, TOKEN_TAG};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuotePosition {
    Opening,
    Continuation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FragmentBoundary {
    Final,
    Continues,
}

/// Continues a string-like state inherited from a preceding source fragment.
pub(super) fn continue_string(bytes: &[u8], state: u32, final_fragment: bool) -> (usize, u32) {
    let mode = state & 0xff;
    let auxiliary = state >> AUX_SHIFT;
    match mode {
        MODE_RAW => {
            let quote = (auxiliary & 0xff) as u8;
            let hashes = (auxiliary >> 8).min(255) as usize;
            scan_raw(bytes, 0, quote, hashes)
        }
        MODE_TRIPLE => {
            let quote = auxiliary as u8;
            scan_triple(bytes, 0, quote)
        }
        MODE_STRING => {
            let quote = auxiliary as u8;
            let (end, state_out) = scan_quoted(
                bytes,
                0,
                quote,
                QuotePosition::Continuation,
                fragment_boundary(final_fragment),
            );
            (end, state_out)
        }
        _ => (bytes.len(), 0),
    }
}

/// Scans a C-style block comment and returns the remaining nested depth.
pub(super) fn scan_block_comment(
    bytes: &[u8],
    start: usize,
    mut depth: u32,
    nested: bool,
) -> (usize, u32) {
    let mut cursor = start;
    while cursor + 1 < bytes.len() {
        if nested && starts_with(bytes, cursor, b"/*") {
            depth = depth.saturating_add(1);
            cursor += 2;
        } else if starts_with(bytes, cursor, b"*/") {
            depth = depth.saturating_sub(1);
            cursor += 2;
            if depth == 0 {
                return (cursor, 0);
            }
        } else {
            cursor += 1;
        }
    }
    (bytes.len(), depth)
}

/// Converts the fragment flag into the explicit string-delimiter boundary state.
pub(super) fn fragment_boundary(final_fragment: bool) -> FragmentBoundary {
    if final_fragment {
        FragmentBoundary::Final
    } else {
        FragmentBoundary::Continues
    }
}

/// Scans a quoted string with backslash escapes and optional fragment continuation.
pub(super) fn scan_quoted(
    bytes: &[u8],
    start: usize,
    quote: u8,
    position: QuotePosition,
    boundary: FragmentBoundary,
) -> (usize, u32) {
    let mut cursor = match position {
        QuotePosition::Opening => start.saturating_add(1),
        QuotePosition::Continuation => start,
    };
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' {
            cursor = (cursor + 2).min(bytes.len());
        } else if bytes[cursor] == quote {
            return (cursor + 1, 0);
        } else {
            cursor += char_width(bytes, cursor);
        }
    }
    let state = match boundary {
        FragmentBoundary::Final => 0,
        FragmentBoundary::Continues => MODE_STRING | (u32::from(quote) << AUX_SHIFT),
    };
    (bytes.len(), state)
}

/// Scans a Rust raw or Go/JavaScript template string and retains its closing delimiter.
pub(super) fn scan_raw(bytes: &[u8], start: usize, quote: u8, hashes: usize) -> (usize, u32) {
    let mut cursor = start;
    while cursor < bytes.len() {
        if bytes[cursor] == quote {
            let after = cursor + 1;
            let matched = (0..hashes).all(|offset| bytes.get(after + offset) == Some(&b'#'));
            if matched {
                return (after + hashes, 0);
            }
        }
        cursor += 1;
    }
    let auxiliary = u32::from(quote) | ((hashes.min(255) as u32) << 8);
    (bytes.len(), MODE_RAW | (auxiliary << AUX_SHIFT))
}

/// Scans a Python or TOML triple-quoted string.
pub(super) fn scan_triple(bytes: &[u8], start: usize, quote: u8) -> (usize, u32) {
    let mut cursor = start;
    while cursor + 2 < bytes.len() {
        if bytes[cursor] == quote && bytes[cursor + 1] == quote && bytes[cursor + 2] == quote {
            return (cursor + 3, 0);
        }
        cursor += char_width(bytes, cursor);
    }
    (bytes.len(), MODE_TRIPLE | (u32::from(quote) << AUX_SHIFT))
}

/// Finds a line comment marker supported by the selected language.
pub(super) fn starts_line_comment(language: Language, bytes: &[u8], cursor: usize) -> bool {
    (language.has_slash_line_comments() && starts_with(bytes, cursor, b"//"))
        || (language.has_hash_line_comments() && bytes[cursor] == b'#')
        || (matches!(language, Language::Sql | Language::Lua) && starts_with(bytes, cursor, b"--"))
        || (language == Language::Ini && bytes[cursor] == b';')
}

/// Finds a language-specific raw string opener at the given byte position.
pub(super) fn raw_string_open(
    language: Language,
    bytes: &[u8],
    cursor: usize,
) -> Option<(usize, u8, usize)> {
    if matches!(language, Language::Rust) {
        let mut quote = cursor;
        if starts_with(bytes, cursor, b"br") || starts_with(bytes, cursor, b"rb") {
            quote += 2;
        } else if bytes.get(cursor) == Some(&b'r') {
            quote += 1;
        } else {
            return None;
        }
        let hashes_start = quote;
        while bytes.get(quote) == Some(&b'#') && quote - hashes_start < 255 {
            quote += 1;
        }
        if bytes.get(quote) == Some(&b'"') {
            return Some((quote + 1 - cursor, b'"', quote - hashes_start));
        }
    }
    if (language == Language::Go
        || matches!(
            language,
            Language::JavaScript | Language::TypeScript | Language::Jsx | Language::Tsx
        ))
        && bytes.get(cursor) == Some(&b'`')
    {
        return Some((1, b'`', 0));
    }
    None
}

/// Finds Python, TOML, or Kotlin triple-quoted string openers, including Python string prefixes.
pub(super) fn triple_string_open(
    language: Language,
    bytes: &[u8],
    cursor: usize,
) -> Option<(usize, u8)> {
    if !matches!(
        language,
        Language::Python | Language::Toml | Language::Kotlin
    ) {
        return None;
    }
    let mut quote = cursor;
    if language == Language::Python {
        while quote < bytes.len() && bytes[quote].is_ascii_alphabetic() && quote - cursor < 2 {
            quote += 1;
        }
    }
    let delimiter = *bytes.get(quote)?;
    let valid_quote = if language == Language::Kotlin {
        delimiter == b'"'
    } else {
        matches!(delimiter, b'\'' | b'"')
    };
    (valid_quote
        && bytes.get(quote + 1) == Some(&delimiter)
        && bytes.get(quote + 2) == Some(&delimiter))
    .then_some((quote, delimiter))
}

/// Finds a closing delimiter and reports whether it was present.
pub(super) fn scan_until(bytes: &[u8], start: usize, delimiter: &[u8]) -> (usize, bool) {
    if delimiter.is_empty() || start > bytes.len() {
        return (bytes.len(), false);
    }
    if let Some(offset) = bytes[start..]
        .windows(delimiter.len())
        .position(|window| window == delimiter)
    {
        (start + offset + delimiter.len(), true)
    } else {
        (bytes.len(), false)
    }
}

/// Detects an opening Markdown fence (`0..=3` leading spaces) and stores its marker and width.
///
/// Four or more leading spaces denote an indented code block in `CommonMark`, never a fence.
pub(super) fn scan_fence_open(bytes: &[u8]) -> Option<(usize, u32)> {
    let mut cursor = 0;
    while bytes.get(cursor).is_some_and(|b| *b == b' ') {
        cursor += 1;
    }
    if cursor > 3 {
        return None;
    }
    let marker = *bytes.get(cursor)?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let start = cursor;
    while bytes.get(cursor) == Some(&marker) {
        cursor += 1;
    }
    let length = cursor - start;
    // Backtick info strings cannot contain additional backticks (that is an inline code span).
    if marker == b'`' && bytes[cursor..].contains(&b'`') {
        return None;
    }
    (length >= 3).then_some((
        bytes.len(),
        u32::from(marker) | ((length.min(255) as u32) << 8),
    ))
}

/// Detects a closing Markdown fence using its marker, minimum width, and trailing-space rule.
///
/// Trailing non-whitespace (for example an embedded ` ```rust ` example) never closes the fence.
pub(super) fn scan_fence_close(bytes: &[u8], marker: u32) -> (usize, bool) {
    let character = (marker & 0xff) as u8;
    let minimum = (marker >> 8).max(3) as usize;
    let mut cursor = 0;
    while bytes.get(cursor).is_some_and(|b| *b == b' ') {
        cursor += 1;
    }
    if cursor > 3 {
        return (bytes.len(), false);
    }
    let start = cursor;
    while bytes.get(cursor) == Some(&character) {
        cursor += 1;
    }
    let trailing_ok = bytes[cursor..].iter().all(u8::is_ascii_whitespace);
    (bytes.len(), cursor - start >= minimum && trailing_ok)
}

/// Scans an HTML or XML tag and separates quoted attribute values into string spans.
pub(super) fn scan_html_tag(bytes: &[u8], start: usize, out: &mut Vec<HighlightSpan>) -> usize {
    let end = scan_tag(bytes, start);
    let mut cursor = start;
    while cursor < end {
        if bytes[cursor] == b'\'' || bytes[cursor] == b'"' {
            let quote = bytes[cursor];
            let (string_end, _) = scan_quoted(
                bytes,
                cursor,
                quote,
                QuotePosition::Opening,
                FragmentBoundary::Final,
            );
            push_span(out, cursor, string_end, TOKEN_STRING);
            cursor = string_end;
        } else {
            let segment_start = cursor;
            while cursor < end && bytes[cursor] != b'\'' && bytes[cursor] != b'"' {
                cursor += 1;
            }
            push_span(out, segment_start, cursor, TOKEN_TAG);
        }
    }
    end
}

/// Detects an unquoted YAML mapping key starting at `cursor` (after indentation or `- `).
pub(super) fn scan_yaml_key(bytes: &[u8], cursor: usize) -> Option<usize> {
    let mut prefix = 0_usize;
    while prefix < cursor && is_space(bytes[prefix]) {
        prefix += 1;
    }
    let after_dash = if bytes.get(prefix) == Some(&b'-')
        && bytes.get(prefix + 1).is_some_and(|byte| is_space(*byte))
    {
        let mut idx = prefix + 1;
        while idx < cursor && is_space(bytes[idx]) {
            idx += 1;
        }
        idx
    } else {
        prefix
    };
    if cursor != prefix && cursor != after_dash {
        return None;
    }
    let first = *bytes.get(cursor)?;
    if !(first.is_ascii_alphanumeric() || first == b'_' || first == b'.') {
        return None;
    }
    let mut end = cursor + 1;
    while end < bytes.len()
        && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'_' | b'.' | b'-'))
    {
        end += 1;
    }
    (bytes.get(end) == Some(&b':')
        && bytes
            .get(end + 1)
            .is_none_or(|next| next.is_ascii_whitespace()))
    .then_some(end)
}

/// Scans an HTML tag through its next `>` delimiter.
fn scan_tag(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| *byte == b'>')
        .map_or(bytes.len(), |offset| start + offset + 1)
}

/// Checks whether a quote begins a closed character literal rather than a Rust lifetime.
pub(super) fn has_char_close(bytes: &[u8], start: usize) -> bool {
    let mut cursor = start + 1;
    while cursor < bytes.len() && bytes[cursor] != b'\'' && bytes[cursor] != b'\\' {
        cursor += char_width(bytes, cursor);
    }
    bytes.get(cursor) == Some(&b'\'')
}

/// Appends a non-empty highlight interval when both endpoints fit the frozen `u32` span ABI.
pub(super) fn push_span(out: &mut Vec<HighlightSpan>, start: usize, end: usize, kind: u16) {
    if end <= start {
        return;
    }
    if let (Ok(start), Ok(end)) = (u32::try_from(start), u32::try_from(end)) {
        out.push(HighlightSpan::new(start, end, kind, 0));
    }
}

/// Tests whether a byte offset begins with an ASCII delimiter.
pub(super) fn starts_with(bytes: &[u8], cursor: usize, needle: &[u8]) -> bool {
    bytes.get(cursor..cursor.saturating_add(needle.len())) == Some(needle)
}

/// Reports whether a byte is ASCII whitespace.
pub(super) fn is_space(byte: u8) -> bool {
    byte.is_ascii_whitespace()
}

/// Reports whether a byte can begin an identifier.
pub(super) fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

/// Reports whether a byte can continue an identifier.
pub(super) fn is_ident_continue(byte: u8) -> bool {
    is_ident_start(byte) || byte.is_ascii_digit()
}

/// Returns the length of one UTF-8 scalar starting at a known valid boundary.
pub(super) fn char_width(bytes: &[u8], cursor: usize) -> usize {
    let first = bytes.get(cursor).copied().unwrap_or_default();
    if first < 0x80 {
        1
    } else if first & 0xe0 == 0xc0 {
        2
    } else if first & 0xf0 == 0xe0 {
        3
    } else {
        4
    }
}
