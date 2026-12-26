// @author kongweiguang

//! Pure, UTF-8-safe editing ergonomics helpers shared by editor surfaces and commands.

use crate::Language;

/// Maximum byte window inspected when searching for a matching bracket.
const MAX_BRACKET_SCAN_BYTES: usize = 64 * 1024;
/// Maximum Unicode scalar count inspected when searching for a matching bracket.
const MAX_BRACKET_SCAN_CHARS: usize = 4_096;

/// Character equivalence classes used for word-selection boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    /// ASCII identifier characters (`[A-Za-z0-9_]`).
    AsciiWord,
    /// CJK ideograph runs.
    Cjk,
    /// Unicode whitespace runs.
    Whitespace,
    /// Punctuation, symbols, and other non-word characters.
    Punctuation,
}

/// Returns the `(start_byte, end_byte)` word-selection bounds surrounding `byte_offset`.
///
/// Clamps `byte_offset` safely to a UTF-8 character boundary within `0..=line.len()`.
/// When `byte_offset` sits at EOF on a non-empty line, the run immediately before EOF is
/// selected so trailing-cursor selection remains intuitive.
#[must_use]
pub fn word_bounds_at(line: &str, byte_offset: usize) -> (usize, usize) {
    if line.is_empty() {
        return (0, 0);
    }
    let caret = clamp_char_boundary(line, byte_offset);
    let (mut start, mut end, anchor) = if caret == line.len() {
        let Some(ch) = line[..caret].chars().next_back() else {
            return (0, 0);
        };
        (caret - ch.len_utf8(), caret, ch)
    } else {
        let Some(ch) = line[caret..].chars().next() else {
            return (caret, caret);
        };
        (caret, caret + ch.len_utf8(), ch)
    };
    let target = classify_char(anchor);
    if target == CharClass::Cjk && is_cjk_particle(anchor) {
        return (start, end);
    }
    while let Some(prev) = line[..start].chars().next_back() {
        if classify_char(prev) != target || (target == CharClass::Cjk && is_cjk_particle(prev)) {
            break;
        }
        start -= prev.len_utf8();
    }
    while let Some(next) = line[end..].chars().next() {
        if classify_char(next) != target || (target == CharClass::Cjk && is_cjk_particle(next)) {
            break;
        }
        end += next.len_utf8();
    }
    (start, end)
}

/// Common single-character CJK particles / function words used as natural double-click boundaries
/// so double-clicking inside Chinese prose selects a local phrase rather than an entire sentence.
const fn is_cjk_particle(ch: char) -> bool {
    matches!(
        ch,
        '的' | '了' | '是' | '在' | '和' | '与' | '及' | '或' | '而' | '但' | '被' | '把' | '给'
            | '到' | '从' | '为' | '以' | '于' | '之' | '也' | '都' | '就' | '便' | '却' | '很'
            | '这' | '那' | '着' | '过' | '得' | '地'
    )
}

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
    let caret = clamp_char_boundary(text, caret_byte);
    if let Some(prev) = text[..caret].chars().next_back() {
        let anchor = caret - prev.len_utf8();
        if let Some(pair) = match_bracket_at(text, anchor, prev) {
            return Some(pair);
        }
    }
    let current = text[caret..].chars().next()?;
    match_bracket_at(text, caret, current)
}

/// Computes the leading indentation for a newly inserted line after `line_before_cursor`.
///
/// Preserves existing leading whitespace and appends one indent level when the trimmed line
/// ends with `{`, `(`, `[`, or `:` (supporting C-like, Rust, Python, and YAML blocks).
#[must_use]
pub fn auto_indent_after_newline(line_before_cursor: &str, tab_width: usize) -> String {
    let leading_len = line_before_cursor.len() - line_before_cursor.trim_start().len();
    let leading = &line_before_cursor[..leading_len];
    let mut indent = leading.to_owned();
    if line_before_cursor
        .trim_end()
        .ends_with(['{', '(', '[', ':'])
    {
        if leading.starts_with('\t') {
            indent.push('\t');
        } else {
            indent.extend(std::iter::repeat_n(' ', tab_width));
        }
    }
    indent
}

/// Returns the `(prefix, suffix)` comment delimiter pair for line-comment toggling.
///
/// Returns `None` when no language is selected or when the format has no single-line
/// toggle convention (such as Markdown).
#[must_use]
pub const fn comment_prefix_for(
    language: Option<Language>,
) -> Option<(&'static str, &'static str)> {
    let Some(language) = language else {
        return None;
    };
    match language {
        Language::Rust
        | Language::C
        | Language::Cpp
        | Language::CSharp
        | Language::Hlsl
        | Language::Glsl
        | Language::Wgsl
        | Language::Java
        | Language::Kotlin
        | Language::JavaScript
        | Language::TypeScript
        | Language::Jsx
        | Language::Tsx
        | Language::Go
        | Language::Php
        | Language::Swift
        | Language::Zig
        | Language::Json => Some(("// ", "")),
        Language::Python
        | Language::Ruby
        | Language::Toml
        | Language::Yaml
        | Language::GitIgnore
        | Language::Shell
        | Language::PowerShell
        | Language::Dockerfile
        | Language::Makefile
        | Language::CMake => Some(("# ", "")),
        Language::Sql | Language::Lua => Some(("-- ", "")),
        Language::Ini => Some(("; ", "")),
        Language::Html | Language::Xml => Some(("<!-- ", " -->")),
        Language::Css => Some(("/* ", " */")),
        Language::Markdown => None,
    }
}

/// Uniformly comments or uncomments `lines` using `(prefix, suffix)`.
///
/// Non-empty lines are uncommented only when every non-empty line is already commented.
/// When commenting, `prefix` is inserted at the shared minimum indentation across all
/// non-empty lines so blocks stay visually aligned and round-trip cleanly.
#[must_use]
pub fn toggle_line_comments(lines: &[&str], prefix: &str, suffix: &str) -> Vec<String> {
    if lines.is_empty() || (prefix.is_empty() && suffix.is_empty()) {
        return lines.iter().map(|line| (*line).to_owned()).collect();
    }
    let mut has_non_empty = false;
    let mut all_commented = true;
    let mut min_indent = usize::MAX;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        has_non_empty = true;
        if !line_is_commented(line, prefix, suffix) {
            all_commented = false;
        }
        let indent = line.len() - line.trim_start().len();
        min_indent = min_indent.min(indent);
    }
    if !has_non_empty {
        return lines.iter().map(|line| (*line).to_owned()).collect();
    }
    if all_commented {
        lines
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    (*line).to_owned()
                } else {
                    uncomment_line(line, prefix, suffix)
                }
            })
            .collect()
    } else {
        lines
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    (*line).to_owned()
                } else {
                    let insert_at = clamp_char_boundary(line, min_indent);
                    let mut out = String::with_capacity(line.len() + prefix.len() + suffix.len());
                    out.push_str(&line[..insert_at]);
                    out.push_str(prefix);
                    out.push_str(&line[insert_at..]);
                    out.push_str(suffix);
                    out
                }
            })
            .collect()
    }
}

/// Returns the matching auto-closing delimiter for common bracket and quote characters.
#[must_use]
pub const fn closing_pair_for(ch: char) -> Option<char> {
    match ch {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        _ => None,
    }
}

/// Clamps `byte_offset` backward to a valid UTF-8 character boundary within `text`.
fn clamp_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut index = byte_offset.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Classifies a Unicode scalar into a word-selection run category.
fn classify_char(ch: char) -> CharClass {
    if ch.is_ascii_alphanumeric() || ch == '_' {
        CharClass::AsciiWord
    } else if ch.is_whitespace() {
        CharClass::Whitespace
    } else if is_cjk_ideograph(ch) {
        CharClass::Cjk
    } else {
        CharClass::Punctuation
    }
}

/// Reports whether `ch` belongs to a CJK Unified or Compatibility Ideograph block.
fn is_cjk_ideograph(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{323AF}'
    )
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
    let limit = clamp_char_boundary(text, open_byte.saturating_add(MAX_BRACKET_SCAN_BYTES));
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
    let byte_floor = clamp_char_boundary(text, end.saturating_sub(MAX_BRACKET_SCAN_BYTES));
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

/// Reports whether a non-empty line already carries the comment prefix (and suffix, if any).
fn line_is_commented(line: &str, prefix: &str, suffix: &str) -> bool {
    let body = line.trim_start();
    let trimmed_prefix = prefix.trim_end();
    let has_prefix = body.starts_with(prefix)
        || (!trimmed_prefix.is_empty() && body.starts_with(trimmed_prefix));
    if !has_prefix {
        return false;
    }
    if suffix.is_empty() {
        return true;
    }
    let tail = body.trim_end();
    let trimmed_suffix = suffix.trim_start();
    tail.ends_with(suffix) || (!trimmed_suffix.is_empty() && tail.ends_with(trimmed_suffix))
}

/// Removes one comment prefix/suffix pair from a line previously validated by `line_is_commented`.
fn uncomment_line(line: &str, prefix: &str, suffix: &str) -> String {
    let leading_len = line.len() - line.trim_start().len();
    let leading = &line[..leading_len];
    let body = &line[leading_len..];
    let trimmed_prefix = prefix.trim_end();
    let after_prefix = body
        .strip_prefix(prefix)
        .or_else(|| {
            (!trimmed_prefix.is_empty())
                .then(|| body.strip_prefix(trimmed_prefix))
                .flatten()
        })
        .unwrap_or(body);
    let inner = if suffix.is_empty() {
        after_prefix
    } else {
        let trimmed_end_len = after_prefix.trim_end().len();
        let without_trailing = &after_prefix[..trimmed_end_len];
        let trimmed_suffix = suffix.trim_start();
        without_trailing
            .strip_suffix(suffix)
            .or_else(|| {
                (!trimmed_suffix.is_empty())
                    .then(|| without_trailing.strip_suffix(trimmed_suffix))
                    .flatten()
            })
            .unwrap_or(without_trailing)
    };
    let mut out = String::with_capacity(leading.len() + inner.len());
    out.push_str(leading);
    out.push_str(inner);
    out
}
