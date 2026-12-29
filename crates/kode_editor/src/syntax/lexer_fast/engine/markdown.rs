// @author kongweiguang

//! Line-oriented Markdown tokenizer supporting fenced code, headings, emphasis, links, and lists.

use super::helpers::{char_width, is_space, push_span, scan_fence_close, scan_fence_open};
use super::{AUX_SHIFT, MODE_MARKDOWN_FENCE, MODE_MASK};
use crate::{
    HighlightSpan, LexerState, TOKEN_ATTRIBUTE, TOKEN_COMMENT, TOKEN_FUNCTION, TOKEN_KEYWORD,
    TOKEN_MARKDOWN_CODE, TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG, TOKEN_TYPE,
};

/// Scans one Markdown line, tracking fenced code blocks across line boundaries.
///
/// Each Markdown construct maps to a dedicated `TOKEN_*` category so downstream role mappers
/// never need fragile line-prefix heuristics (for example `# comment` inside a bash fence
/// always emits `TOKEN_MARKDOWN_CODE`, never the heading token `TOKEN_FUNCTION`).
pub(super) fn tokenize_markdown_line(
    bytes: &[u8],
    state_in: LexerState,
    out: &mut Vec<HighlightSpan>,
) -> LexerState {
    let state = state_in.0;
    if state & MODE_MASK == MODE_MARKDOWN_FENCE {
        let (end, closes) = scan_fence_close(bytes, state >> AUX_SHIFT);
        if end > 0 {
            push_span(out, 0, end, TOKEN_MARKDOWN_CODE);
        }
        return if closes {
            LexerState::INITIAL
        } else {
            state_in
        };
    }
    if let Some((end, marker)) = scan_fence_open(bytes) {
        push_span(out, 0, end, TOKEN_MARKDOWN_CODE);
        return LexerState(MODE_MARKDOWN_FENCE | (marker << AUX_SHIFT));
    }

    let Some(first) = bytes.iter().position(|byte| !is_space(*byte)) else {
        return LexerState::INITIAL;
    };

    if is_horizontal_rule(&bytes[first..]) {
        push_span(out, first, bytes.len(), TOKEN_TAG);
        return LexerState::INITIAL;
    }

    if is_atx_heading(&bytes[first..]) {
        push_span(out, first, bytes.len(), TOKEN_FUNCTION);
        return LexerState::INITIAL;
    }

    let mut cursor = first;
    if let Some(after_quote) = scan_blockquote_prefix(bytes, cursor) {
        push_span(out, cursor, after_quote, TOKEN_TYPE);
        cursor = after_quote;
        while cursor < bytes.len() && is_space(bytes[cursor]) {
            cursor += 1;
        }
    }

    if cursor < bytes.len()
        && let Some(marker_end) = scan_list_marker(bytes, cursor)
    {
        push_span(out, cursor, marker_end, TOKEN_NUMBER);
        cursor = marker_end;
    }

    scan_inline_markdown(bytes, cursor, out);
    LexerState::INITIAL
}

/// Matches a `CommonMark` thematic break (`---`, `***`, `___`, 3+ identical chars with spaces).
fn is_horizontal_rule(trimmed: &[u8]) -> bool {
    let Some(&marker) = trimmed.first() else {
        return false;
    };
    if !matches!(marker, b'-' | b'*' | b'_') {
        return false;
    }
    let mut count = 0_usize;
    for &byte in trimmed {
        if byte == marker {
            count += 1;
        } else if !is_space(byte) {
            return false;
        }
    }
    count >= 3
}

/// Matches an ATX heading (`1..=6` `#` followed by whitespace or end-of-line).
fn is_atx_heading(trimmed: &[u8]) -> bool {
    let hashes = trimmed.iter().take_while(|&&b| b == b'#').count();
    (1..=6).contains(&hashes) && trimmed.get(hashes).is_none_or(|b| is_space(*b))
}

/// Advances across leading blockquote markers (`> ` or `>> `), returning the exclusive end byte.
fn scan_blockquote_prefix(bytes: &[u8], start: usize) -> Option<usize> {
    let mut cursor = start;
    let mut saw_gt = false;
    while cursor < bytes.len() {
        if bytes[cursor] == b'>' {
            saw_gt = true;
            cursor += 1;
            if bytes.get(cursor).is_some_and(|b| *b == b' ' || *b == b'\t') {
                cursor += 1;
            }
        } else {
            break;
        }
    }
    saw_gt.then_some(cursor)
}

/// Matches an unordered (`- `, `* `, `+ `) or ordered (`1. `, `1) `) list marker.
fn scan_list_marker(bytes: &[u8], start: usize) -> Option<usize> {
    let rest = bytes.get(start..)?;
    if rest.len() >= 2
        && matches!(rest[0], b'-' | b'*' | b'+')
        && matches!(rest[1], b' ' | b'\t')
    {
        return Some(start + 1);
    }
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0
        && digits <= 9
        && matches!(rest.get(digits), Some(b'.' | b')'))
        && matches!(rest.get(digits + 1), Some(b' ' | b'\t'))
    {
        return Some(start + digits + 1);
    }
    None
}

/// Scans inline code, links/images, bold, and italic spans within one line fragment.
fn scan_inline_markdown(bytes: &[u8], mut cursor: usize, out: &mut Vec<HighlightSpan>) {
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\\' && cursor + 1 < bytes.len() {
            cursor += 1 + char_width(bytes, cursor + 1);
            continue;
        }
        if byte == b'`' {
            let tick_len = count_run(bytes, cursor, b'`');
            if let Some(end) = find_closing_backticks(bytes, cursor + tick_len, tick_len) {
                push_span(out, cursor, end, TOKEN_STRING);
                cursor = end;
                continue;
            }
            cursor += tick_len;
            continue;
        }
        if (byte == b'[' || (byte == b'!' && bytes.get(cursor + 1) == Some(&b'[')))
            && let Some(end) = scan_inline_link(bytes, cursor)
        {
            push_span(out, cursor, end, TOKEN_ATTRIBUTE);
            cursor = end;
            continue;
        }
        if (byte == b'*' || byte == b'_')
            && let Some((end, kind)) = scan_emphasis(bytes, cursor, byte)
        {
            push_span(out, cursor, end, kind);
            cursor = end;
            continue;
        }
        cursor += char_width(bytes, cursor);
    }
}

/// Finds a matching backtick run of exact length `tick_len` on the same line.
fn find_closing_backticks(bytes: &[u8], mut cursor: usize, tick_len: usize) -> Option<usize> {
    while cursor < bytes.len() {
        if bytes[cursor] == b'`' {
            let run = count_run(bytes, cursor, b'`');
            if run == tick_len {
                return Some(cursor + run);
            }
            cursor += run;
            continue;
        }
        cursor += char_width(bytes, cursor);
    }
    None
}

/// Matches `[label](target)` or `![alt](target)` starting at `start`.
fn scan_inline_link(bytes: &[u8], start: usize) -> Option<usize> {
    let bracket_open = if bytes.get(start) == Some(&b'!') {
        start + 1
    } else {
        start
    };
    if bytes.get(bracket_open) != Some(&b'[') {
        return None;
    }
    let mut cursor = bracket_open + 1;
    let mut depth = 1_usize;
    while cursor < bytes.len() && depth > 0 {
        let byte = bytes[cursor];
        if byte == b'\\' && cursor + 1 < bytes.len() {
            cursor += 1 + char_width(bytes, cursor + 1);
            continue;
        }
        if byte == b'[' {
            depth += 1;
        } else if byte == b']' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        cursor += char_width(bytes, cursor);
    }
    if depth != 0 || bytes.get(cursor + 1) != Some(&b'(') {
        return None;
    }
    let mut url_cursor = cursor + 2;
    let mut paren_depth = 1_usize;
    while url_cursor < bytes.len() && paren_depth > 0 {
        let byte = bytes[url_cursor];
        if byte == b'\\' && url_cursor + 1 < bytes.len() {
            url_cursor += 1 + char_width(bytes, url_cursor + 1);
            continue;
        }
        if byte == b'(' {
            paren_depth += 1;
        } else if byte == b')' {
            paren_depth -= 1;
            if paren_depth == 0 {
                return Some(url_cursor + 1);
            }
        }
        url_cursor += char_width(bytes, url_cursor);
    }
    None
}

/// Matches bold (`**...**` / `__...__`) or italic (`*...*` / `_..._`) spans.
///
/// Underscore emphasis requires non-alphanumeric outer word boundaries so identifiers such as
/// `foo_bar_baz` remain unstyled.
fn scan_emphasis(bytes: &[u8], start: usize, marker: u8) -> Option<(usize, u16)> {
    let run = count_run(bytes, start, marker);
    if run != 1 && run != 2 {
        return None;
    }
    if marker == b'_'
        && start > 0
        && bytes[start - 1].is_ascii_alphanumeric()
    {
        return None;
    }
    let inner_start = start + run;
    if inner_start >= bytes.len() || is_space(bytes[inner_start]) {
        return None;
    }
    let mut cursor = inner_start;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\\' && cursor + 1 < bytes.len() {
            cursor += 1 + char_width(bytes, cursor + 1);
            continue;
        }
        if byte == marker {
            let close_run = count_run(bytes, cursor, marker);
            let prev_is_space = cursor > inner_start && is_space(bytes[cursor - 1]);
            let right_boundary_ok = marker != b'_'
                || bytes
                    .get(cursor + run)
                    .is_none_or(|b| !b.is_ascii_alphanumeric());
            if close_run >= run && cursor > inner_start && !prev_is_space && right_boundary_ok {
                let kind = if run == 2 {
                    TOKEN_KEYWORD
                } else {
                    TOKEN_COMMENT
                };
                return Some((cursor + run, kind));
            }
            cursor += close_run;
            continue;
        }
        cursor += char_width(bytes, cursor);
    }
    None
}

/// Counts consecutive occurrences of `needle` starting at `start`.
fn count_run(bytes: &[u8], start: usize, needle: u8) -> usize {
    bytes[start..].iter().take_while(|&&b| b == needle).count()
}
