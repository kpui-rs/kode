// @author kongweiguang
#![deny(unsafe_code)]

//! Format-preserving edits for UI-owned top-level JSONC settings.

use std::fmt::Write as _;

use super::{JsoncError, JsoncErrorKind, JsoncParser};

/// Changes one top-level setting while retaining every byte outside its value span.
///
/// The input and the completed candidate are parsed before publication. Since this function
/// returns a new string, a failed edit cannot mutate the caller's previous valid snapshot.
pub fn update_jsonc_setting(
    source: &str,
    key: &str,
    new_json_literal: &str,
) -> Result<String, JsoncError> {
    let parsed = JsoncParser.parse(source)?;
    if parsed.as_object().is_none() {
        return Err(JsoncError {
            kind: JsoncErrorKind::UnexpectedToken,
            line: parsed.line(),
            column: parsed.column(),
        });
    }
    if key.is_empty() || key.chars().any(|character| character <= '\u{001f}') {
        return Err(error_at(source, 0, JsoncErrorKind::InvalidString));
    }
    parse_replacement_literal(new_json_literal)?;
    let literal = new_json_literal.trim();
    let root = scan_root(source)?;
    let mut output = String::with_capacity(
        source
            .len()
            .saturating_add(literal.len())
            .saturating_add(key.len())
            .saturating_add(8),
    );
    if let Some(property) = root.properties.iter().find(|property| property.key == key) {
        output.push_str(&source[..property.value_start]);
        output.push_str(literal);
        output.push_str(&source[property.value_end..]);
    } else {
        let plan = build_insertion(source, &root, key, literal);
        apply_insertion(source, &plan, &mut output);
    }
    JsoncParser.parse(&output)?;
    Ok(output)
}

/// Validates a UI-owned replacement as strict JSON rather than JSONC.
///
/// The shared parser supplies JSON grammar and limits; this boundary separately rejects JSONC
/// comments and trailing commas so replacement trivia cannot consume neighboring settings.
fn parse_replacement_literal(literal: &str) -> Result<(), JsoncError> {
    reject_jsonc_extensions(literal)?;
    JsoncParser.parse(literal)?;
    Ok(())
}

/// Rejects JSONC-only tokens outside strings while preserving comment-like string content.
fn reject_jsonc_extensions(source: &str) -> Result<(), JsoncError> {
    let bytes = source.as_bytes();
    let mut offset = 0_usize;
    let mut in_string = false;
    let mut escaped = false;
    while offset < bytes.len() {
        let byte = bytes[offset];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            offset += 1;
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'/' if matches!(bytes.get(offset + 1).copied(), Some(b'/' | b'*')) => {
                return Err(error_at(source, offset, JsoncErrorKind::UnexpectedToken));
            }
            b',' => {
                let next = bytes[offset + 1..]
                    .iter()
                    .copied()
                    .find(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
                if matches!(next, Some(b'}' | b']')) {
                    return Err(error_at(source, offset, JsoncErrorKind::UnexpectedToken));
                }
            }
            _ => {}
        }
        offset += 1;
    }
    Ok(())
}

#[derive(Debug)]
struct PropertySpan {
    key: String,
    key_start: usize,
    value_start: usize,
    value_end: usize,
}

#[derive(Debug)]
struct RootSpan {
    close: usize,
    properties: Vec<PropertySpan>,
    last_value_end: usize,
    trailing_start: usize,
    trailing_comma: bool,
}

/// Locates root property values with a lexer rather than reformatting the syntax tree.
fn scan_root(source: &str) -> Result<RootSpan, JsoncError> {
    let open = skip_trivia(source, 0);
    if byte_at(source, open) != Some(b'{') {
        return Err(error_at(source, open, JsoncErrorKind::UnexpectedToken));
    }
    let mut properties = Vec::new();
    let mut cursor = open + 1;
    let mut last_end = cursor;
    let mut last_value_end = cursor;
    let mut trailing_comma = false;
    loop {
        let token = skip_trivia(source, cursor);
        if byte_at(source, token) == Some(b'}') {
            return Ok(RootSpan {
                close: token,
                properties,
                last_value_end,
                trailing_start: last_end,
                trailing_comma,
            });
        }
        let key_start = token;
        if byte_at(source, key_start) != Some(b'"') {
            return Err(error_at(source, key_start, JsoncErrorKind::UnexpectedToken));
        }
        let key_end = skip_string(source, key_start);
        let key_value = JsoncParser.parse(&source[key_start..key_end])?;
        let key = String::from(
            key_value
                .as_str()
                .ok_or_else(|| error_at(source, key_start, JsoncErrorKind::InvalidString))?,
        );
        let colon = skip_trivia(source, key_end);
        if byte_at(source, colon) != Some(b':') {
            return Err(error_at(source, colon, JsoncErrorKind::UnexpectedToken));
        }
        let value_start = skip_trivia(source, colon + 1);
        let value_end = skip_value(source, value_start);
        if value_end <= value_start {
            return Err(error_at(source, value_start, JsoncErrorKind::UnexpectedEnd));
        }
        properties.push(PropertySpan {
            key,
            key_start,
            value_start,
            value_end,
        });
        last_value_end = value_end;
        let after_value = skip_trivia(source, value_end);
        match byte_at(source, after_value) {
            Some(b',') => {
                last_end = after_value + 1;
                trailing_comma = true;
                cursor = last_end;
            }
            Some(b'}') => {
                last_end = value_end;
                trailing_comma = false;
                cursor = after_value;
            }
            Some(_) => {
                return Err(error_at(
                    source,
                    after_value,
                    JsoncErrorKind::UnexpectedToken,
                ));
            }
            None => return Err(error_at(source, after_value, JsoncErrorKind::UnexpectedEnd)),
        }
    }
}

/// Describes the independent comma and property insertions needed for a missing key.
#[derive(Debug)]
struct InsertionPlan {
    comma_at: Option<usize>,
    property_at: usize,
    text: String,
}

/// Creates an insertion whose separator and indentation match the surrounding object.
fn build_insertion(source: &str, root: &RootSpan, key: &str, literal: &str) -> InsertionPlan {
    let multiline = is_multiline(source, root.close);
    let closing_line = line_start(source, root.close);
    let closing_on_own_line = multiline
        && closing_line > root.trailing_start
        && source[closing_line..root.close]
            .chars()
            .all(|character| matches!(character, ' ' | '\t'));
    let suffix = if root.trailing_comma { "," } else { "" };
    if closing_on_own_line {
        let text = format!(
            "{}{}: {}{}{}",
            property_indent(source, root),
            quote_json_string(key),
            literal,
            suffix,
            line_break(source)
        );
        return InsertionPlan {
            comma_at: (!root.properties.is_empty() && !root.trailing_comma)
                .then_some(root.last_value_end),
            property_at: closing_line,
            text,
        };
    }
    let empty_single_line = root.properties.is_empty() && !multiline;
    let property_at = if empty_single_line {
        root.close
    } else {
        root.trailing_start
    };
    let prefix = if !root.properties.is_empty() && !root.trailing_comma {
        ","
    } else {
        ""
    };
    let leading = if multiline {
        format!("{}{}", line_break(source), property_indent(source, root))
    } else if empty_single_line {
        String::new()
    } else {
        String::from(" ")
    };
    InsertionPlan {
        comma_at: None,
        property_at,
        text: format!(
            "{prefix}{leading}{}: {literal}{suffix}",
            quote_json_string(key)
        ),
    }
}

/// Applies a plan in source order so a separate comma cannot invalidate later offsets.
fn apply_insertion(source: &str, plan: &InsertionPlan, output: &mut String) {
    let mut cursor = 0;
    if let Some(comma_at) = plan.comma_at {
        output.push_str(&source[..comma_at]);
        output.push(',');
        cursor = comma_at;
    }
    output.push_str(&source[cursor..plan.property_at]);
    output.push_str(&plan.text);
    output.push_str(&source[plan.property_at..]);
}

/// Returns the line break spelling already used by the document.
fn line_break(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else if source.contains('\n') {
        "\n"
    } else {
        "\r"
    }
}

/// Reuses the first property's indentation, or derives one from the closing brace.
fn property_indent(source: &str, root: &RootSpan) -> String {
    if let Some(first) = root.properties.first() {
        let start = line_start(source, first.key_start);
        let candidate = &source[start..first.key_start];
        if candidate
            .chars()
            .all(|character| matches!(character, ' ' | '\t'))
        {
            return String::from(candidate);
        }
    }
    let start = line_start(source, root.close);
    let closing = &source[start..root.close];
    if closing
        .chars()
        .all(|character| matches!(character, ' ' | '\t'))
    {
        format!("{closing}  ")
    } else {
        String::from("  ")
    }
}

/// Finds the beginning of the line containing an offset.
fn line_start(source: &str, offset: usize) -> usize {
    source
        .get(..offset)
        .unwrap_or("")
        .rfind(['\r', '\n'])
        .map_or(0, |index| index + 1)
}

/// Checks for either Unix or Windows line endings before choosing insertion layout.
fn is_multiline(source: &str, end: usize) -> bool {
    source
        .get(..end)
        .unwrap_or("")
        .chars()
        .any(|character| matches!(character, '\r' | '\n'))
}

/// Skips whitespace and both JSONC comment forms without changing source offsets.
fn skip_trivia(source: &str, mut offset: usize) -> usize {
    loop {
        while matches!(byte_at(source, offset), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            offset += 1;
        }
        if source
            .get(offset..)
            .is_some_and(|rest| rest.starts_with("//"))
        {
            offset += 2;
            while !matches!(byte_at(source, offset), None | Some(b'\r' | b'\n')) {
                offset += char_len(source, offset);
            }
        } else if source
            .get(offset..)
            .is_some_and(|rest| rest.starts_with("/*"))
        {
            if let Some(relative) = source.get(offset + 2..).and_then(|rest| rest.find("*/")) {
                offset += relative + 4;
            } else {
                return source.len();
            }
        } else {
            return offset;
        }
    }
}

/// Skips one validated JSON string, including escaped quotes and UTF-8 scalars.
fn skip_string(source: &str, mut offset: usize) -> usize {
    offset += 1;
    while offset < source.len() {
        match byte_at(source, offset) {
            Some(b'"') => return offset + 1,
            Some(b'\\') => {
                offset += 1;
                offset += char_len(source, offset);
            }
            Some(_) => offset += char_len(source, offset),
            None => return offset,
        }
    }
    offset
}

/// Finds the end of a value while treating nested containers and comments as opaque spans.
fn skip_value(source: &str, offset: usize) -> usize {
    let start = skip_trivia(source, offset);
    match byte_at(source, start) {
        Some(b'"') => skip_string(source, start),
        Some(b'{' | b'[') => skip_container(source, start),
        Some(_) => {
            let mut end = start;
            while let Some(byte) = byte_at(source, end) {
                if matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b',' | b'}' | b']')
                    || is_comment_start(source, end)
                {
                    break;
                }
                end += char_len(source, end);
            }
            end
        }
        None => start,
    }
}

/// Balances a validated array or object without being fooled by strings or comments.
fn skip_container(source: &str, mut offset: usize) -> usize {
    let mut depth = 0_usize;
    while offset < source.len() {
        if byte_at(source, offset) == Some(b'"') {
            offset = skip_string(source, offset);
            continue;
        }
        if is_comment_start(source, offset) {
            offset = skip_trivia(source, offset);
            continue;
        }
        match byte_at(source, offset) {
            Some(b'{' | b'[') => depth = depth.saturating_add(1),
            Some(b'}' | b']') => {
                depth = depth.saturating_sub(1);
                offset += 1;
                if depth == 0 {
                    return offset;
                }
                continue;
            }
            _ => {}
        }
        offset += char_len(source, offset);
    }
    offset
}

/// Returns whether a slash begins a JSONC comment at this offset.
fn is_comment_start(source: &str, offset: usize) -> bool {
    source
        .get(offset..)
        .is_some_and(|rest| rest.starts_with("//") || rest.starts_with("/*"))
}

/// Reads one ASCII grammar byte without crossing a UTF-8 boundary.
fn byte_at(source: &str, offset: usize) -> Option<u8> {
    source.as_bytes().get(offset).copied()
}

/// Returns the full UTF-8 scalar width at a validated boundary.
fn char_len(source: &str, offset: usize) -> usize {
    source
        .get(offset..)
        .and_then(|rest| rest.chars().next())
        .map_or(1, char::len_utf8)
}

/// Quotes a setting key using JSON escaping rather than interpolating untrusted text.
fn quote_json_string(value: &str) -> String {
    let mut output = String::with_capacity(value.len().saturating_add(2));
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character <= '\u{001f}' => {
                let _ = write!(output, "\\u{:04X}", u32::from(character));
            }
            character => output.push(character),
        }
    }
    output.push('"');
    output
}

/// Converts a byte offset to the parser's one-based Unicode scalar coordinates.
fn error_at(source: &str, offset: usize, kind: JsoncErrorKind) -> JsoncError {
    let mut line = 1;
    let mut column = 1;
    let mut previous_was_cr = false;
    for character in source.get(..offset).unwrap_or("").chars() {
        match character {
            '\r' => {
                line += 1;
                column = 1;
                previous_was_cr = true;
            }
            '\n' if previous_was_cr => {
                column = 1;
                previous_was_cr = false;
            }
            '\n' => {
                line += 1;
                column = 1;
                previous_was_cr = false;
            }
            _ => {
                column += 1;
                previous_was_cr = false;
            }
        }
    }
    JsoncError { kind, line, column }
}
