// @author kongweiguang

//! Stateful byte scanner used by the built-in zero-dependency language lexers.

use super::language::{Language, is_keyword, is_shader_semantic_or_builtin, is_type};
use crate::{
    HighlightSpan, LexerState, TOKEN_COMMENT, TOKEN_KEYWORD, TOKEN_MARKDOWN_CODE, TOKEN_NUMBER,
    TOKEN_STRING, TOKEN_TAG, TOKEN_TYPE,
};
use helpers::{
    QuotePosition, char_width, continue_string, fragment_boundary, has_char_close,
    is_ident_continue, is_ident_start, is_space, push_span, raw_string_open, scan_block_comment,
    scan_fence_close, scan_fence_open, scan_html_tag, scan_quoted, scan_raw, scan_triple,
    scan_until, scan_yaml_key, starts_line_comment, starts_with, triple_string_open,
};

mod helpers;

const MODE_MASK: u32 = 0xff;
const MODE_BLOCK: u32 = 1;
const MODE_RAW: u32 = 2;
const MODE_TRIPLE: u32 = 3;
const MODE_HTML_COMMENT: u32 = 4;
const MODE_MARKDOWN_FENCE: u32 = 5;
const MODE_STRING: u32 = 6;
const AUX_SHIFT: u32 = 8;

/// Scans one UTF-8 fragment and retains multiline state when more fragments follow.
pub(super) fn tokenize_fragment(
    language: Language,
    line: &str,
    state_in: LexerState,
    out: &mut Vec<HighlightSpan>,
    final_fragment: bool,
) -> LexerState {
    out.clear();
    let bytes = line.as_bytes();
    let mut cursor = 0_usize;
    let state = state_in.0;
    if language == Language::Markdown {
        return tokenize_markdown_line(bytes, state_in, out);
    }
    if state & MODE_MASK == MODE_BLOCK {
        let depth = (state >> AUX_SHIFT).max(1);
        let (end, next_depth) =
            scan_block_comment(bytes, 0, depth, language.nests_block_comments());
        push_span(out, 0, end, TOKEN_COMMENT);
        if next_depth > 0 {
            return LexerState(MODE_BLOCK | (next_depth << AUX_SHIFT));
        }
        cursor = end;
    } else if state & MODE_MASK == MODE_HTML_COMMENT {
        let (end, closed) = scan_until(bytes, 0, b"-->");
        push_span(out, 0, end, TOKEN_COMMENT);
        if !closed {
            return state_in;
        }
        cursor = end;
    } else if matches!(state & MODE_MASK, MODE_RAW | MODE_TRIPLE | MODE_STRING) {
        let (end, next_state) = continue_string(bytes, state, final_fragment);
        push_span(out, 0, end, TOKEN_STRING);
        if next_state != 0 {
            return LexerState(next_state);
        }
        cursor = end;
    }

    while cursor < bytes.len() {
        if is_space(bytes[cursor]) {
            cursor += 1;
            continue;
        }
        if matches!(language, Language::Html | Language::Xml) && starts_with(bytes, cursor, b"<!--")
        {
            let (end, closed) = scan_until(bytes, cursor, b"-->");
            push_span(out, cursor, end, TOKEN_COMMENT);
            if !closed {
                return LexerState(MODE_HTML_COMMENT);
            }
            cursor = end;
            continue;
        }
        if starts_line_comment(language, bytes, cursor) {
            push_span(out, cursor, bytes.len(), TOKEN_COMMENT);
            break;
        }
        if language == Language::GitIgnore {
            let kind = if cursor == 0 && bytes[cursor] == b'!' {
                TOKEN_KEYWORD
            } else {
                TOKEN_TAG
            };
            push_span(out, cursor, bytes.len(), kind);
            break;
        }
        if starts_with(bytes, cursor, b"/*") {
            let (end, depth) = scan_block_comment(
                bytes,
                cursor.saturating_add(2),
                1,
                language.nests_block_comments(),
            );
            push_span(out, cursor, end, TOKEN_COMMENT);
            if depth > 0 {
                return LexerState(MODE_BLOCK | (depth << AUX_SHIFT));
            }
            cursor = end;
            continue;
        }
        if let Some((prefix, quote, hashes)) = raw_string_open(language, bytes, cursor) {
            let (end, next_state) = scan_raw(bytes, cursor + prefix, quote, hashes);
            push_span(out, cursor, end, TOKEN_STRING);
            if next_state != 0 {
                return LexerState(next_state);
            }
            cursor = end;
            continue;
        }
        if let Some((quote_start, quote_byte)) = triple_string_open(language, bytes, cursor) {
            let (end, next_state) = scan_triple(bytes, quote_start.saturating_add(3), quote_byte);
            push_span(out, cursor, end, TOKEN_STRING);
            if next_state != 0 {
                return LexerState(next_state);
            }
            cursor = end;
            continue;
        }
        if bytes[cursor] == b'\'' || bytes[cursor] == b'"' || bytes[cursor] == b'`' {
            if bytes[cursor] == b'`'
                && language != Language::Go
                && !matches!(
                    language,
                    Language::JavaScript | Language::TypeScript | Language::Jsx | Language::Tsx
                )
            {
                cursor += 1;
                continue;
            }
            if bytes[cursor] == b'\''
                && matches!(
                    language,
                    Language::Rust | Language::C | Language::Cpp | Language::Go
                )
                && !has_char_close(bytes, cursor)
            {
                cursor += char_width(bytes, cursor);
                continue;
            }
            let quote = bytes[cursor];
            let (end, next_state) = scan_quoted(
                bytes,
                cursor,
                quote,
                QuotePosition::Opening,
                fragment_boundary(final_fragment),
            );
            push_span(out, cursor, end, TOKEN_STRING);
            if next_state != 0 {
                return LexerState(next_state);
            }
            cursor = end;
            continue;
        }
        if matches!(language, Language::Hlsl | Language::Glsl)
            && bytes[cursor] == b'#'
            && bytes[..cursor].iter().all(|b| is_space(*b))
        {
            let mut end = cursor + 1;
            while end < bytes.len() && is_space(bytes[end]) {
                end += 1;
            }
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += char_width(bytes, end);
            }
            push_span(out, cursor, end, TOKEN_KEYWORD);
            cursor = end;
            continue;
        }
        if language == Language::Wgsl && bytes[cursor] == b'@' {
            let mut end = cursor + 1;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += char_width(bytes, end);
            }
            if end > cursor + 1 {
                push_span(out, cursor, end, TOKEN_TAG);
                cursor = end;
                continue;
            }
        }
        if matches!(language, Language::Ini | Language::Toml)
            && bytes[..cursor].iter().all(|b| is_space(*b))
        {
            if bytes[cursor] == b'[' {
                let end = bytes[cursor..]
                    .iter()
                    .position(|b| *b == b']')
                    .map_or(bytes.len(), |offset| cursor + offset + 1);
                push_span(out, cursor, end, TOKEN_TAG);
                cursor = end;
                continue;
            }
            if let Some(eq_offset) = bytes[cursor..].iter().position(|b| *b == b'=') {
                let candidate = &bytes[cursor..cursor + eq_offset];
                let valid_key = !candidate.is_empty()
                    && candidate
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'-' | b'.' | b' ' | b'\t'));
                if valid_key {
                    let trimmed_end = candidate
                        .iter()
                        .rposition(|b| !is_space(*b))
                        .map_or(cursor, |offset| cursor + offset + 1);
                    if trimmed_end > cursor {
                        push_span(out, cursor, trimmed_end, TOKEN_TAG);
                        cursor = trimmed_end;
                        continue;
                    }
                }
            }
        }
        if matches!(language, Language::Html | Language::Xml) && bytes[cursor] == b'<' {
            cursor = scan_html_tag(bytes, cursor, out);
            continue;
        }
        if language == Language::Yaml
            && let Some(key_end) = scan_yaml_key(bytes, cursor)
        {
            push_span(out, cursor, key_end, TOKEN_TAG);
            cursor = key_end;
            continue;
        }
        if bytes[cursor].is_ascii_digit() {
            let start = cursor;
            cursor += 1;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric()
                    || bytes[cursor] == b'_'
                    || (bytes[cursor] == b'.'
                        && bytes.get(cursor + 1).is_some_and(u8::is_ascii_digit)))
            {
                cursor += 1;
            }
            push_span(out, start, cursor, TOKEN_NUMBER);
            continue;
        }
        if is_ident_start(bytes[cursor]) {
            let start = cursor;
            cursor += char_width(bytes, cursor);
            while cursor < bytes.len() && is_ident_continue(bytes[cursor]) {
                cursor += char_width(bytes, cursor);
            }
            if let Some(word) = line.get(start..cursor) {
                if is_keyword(language, word) {
                    push_span(out, start, cursor, TOKEN_KEYWORD);
                } else if is_type(language, word) {
                    push_span(out, start, cursor, TOKEN_TYPE);
                } else if is_shader_semantic_or_builtin(language, word) {
                    push_span(out, start, cursor, TOKEN_TAG);
                }
            }
            continue;
        }
        cursor += char_width(bytes, cursor);
    }
    LexerState::INITIAL
}

/// Scans one Markdown fragment, tracking fenced code blocks across line boundaries.
fn tokenize_markdown_line(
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
    if let Some(cursor) = bytes.iter().position(|byte| !is_space(*byte))
        && (bytes[cursor] == b'#' || starts_with(bytes, cursor, b"["))
    {
        push_span(out, cursor, bytes.len(), TOKEN_KEYWORD);
    }
    LexerState::INITIAL
}
