// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency parser for a spec-aligned subset of Project Fluent (`.ftl`).
//!
//! Supports comments (`#`, `##`, `###`), namespaced keys (`a-b` and `a.b`),
//! indented multi-line continuations, escaped braces/backslashes, `{ $param }`
//! interpolation, `{ other-key }` message references, and `{ $var -> ... }`
//! select expressions with exact numeric, CLDR keyword, or string variants.

use std::collections::BTreeSet;

use super::ast::{FtlParseError, MessagePattern, ParsedCatalog, PatternPart, SelectVariant};

/// Parses a Fluent `.ftl` resource string into a validated `ParsedCatalog`.
///
/// Rejects duplicate keys, missing `=`, unclosed braces, and select expressions
/// lacking exactly one default `*[...]` variant.
pub fn parse_ftl(source: &str) -> Result<ParsedCatalog, FtlParseError> {
    let lines: Vec<&str> = crate::decode_text_input(source).lines().collect();
    let mut catalog = ParsedCatalog::new();
    let mut idx = 0;

    while idx < lines.len() {
        let raw_line = lines[idx];
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            idx += 1;
            continue;
        }
        let start_line = idx + 1;
        if raw_line.starts_with(' ') || raw_line.starts_with('\t') {
            return Err(FtlParseError::new(
                start_line,
                "unexpected indented line outside a message",
            ));
        }

        let Some(eq_pos) = raw_line.find('=') else {
            return Err(FtlParseError::new(
                start_line,
                "expected '=' in message definition",
            ));
        };
        let raw_key = raw_line[..eq_pos].trim();
        let (is_term, key) = match raw_key.strip_prefix('-') {
            Some(term_name) => (true, term_name),
            None => (false, raw_key),
        };
        validate_message_key(key, start_line)?;
        if is_term && catalog.get_term(key).is_some() {
            return Err(FtlParseError::new(
                start_line,
                format!("duplicate term key '-{key}'"),
            ));
        }
        if !is_term && catalog.get(key).is_some() {
            return Err(FtlParseError::new(
                start_line,
                format!("duplicate message key '{key}'"),
            ));
        }

        let first_rhs = raw_line[eq_pos + 1..].trim_start();
        let (pattern, next_idx) = parse_message_value(first_rhs, &lines, idx + 1, start_line)?;
        if is_term {
            catalog.insert_term(key.to_owned(), pattern);
        } else {
            catalog.insert(key.to_owned(), pattern);
        }
        idx = next_idx;
    }

    Ok(catalog)
}

fn validate_message_key(key: &str, line: usize) -> Result<(), FtlParseError> {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return Err(FtlParseError::new(line, "message key cannot be empty"));
    };
    if !first.is_ascii_alphabetic() {
        return Err(FtlParseError::new(
            line,
            format!("message key '{key}' must start with an ASCII letter"),
        ));
    }
    if !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')) {
        return Err(FtlParseError::new(
            line,
            format!("message key '{key}' contains invalid characters"),
        ));
    }
    Ok(())
}

fn parse_message_value(
    first_rhs: &str,
    lines: &[&str],
    mut next_idx: usize,
    start_line: usize,
) -> Result<(MessagePattern, usize), FtlParseError> {
    let mut buffer = String::from(first_rhs);
    let mut brace_depth = count_unescaped_brace_delta(first_rhs);

    while next_idx < lines.len() {
        let candidate = lines[next_idx];
        let trimmed = candidate.trim();
        if brace_depth > 0 {
            buffer.push('\n');
            buffer.push_str(candidate);
            brace_depth += count_unescaped_brace_delta(candidate);
            next_idx += 1;
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            break;
        }
        if candidate.starts_with(' ') || candidate.starts_with('\t') {
            if !buffer.is_empty() {
                buffer.push('\n');
            }
            buffer.push_str(candidate.trim_start());
            brace_depth += count_unescaped_brace_delta(candidate);
            next_idx += 1;
        } else {
            break;
        }
    }

    if brace_depth > 0 {
        return Err(FtlParseError::new(
            start_line,
            "unclosed '{' in message value",
        ));
    }
    if brace_depth < 0 {
        return Err(FtlParseError::new(
            start_line,
            "unmatched '}' in message value",
        ));
    }

    let pattern = parse_pattern(&buffer, start_line)?;
    Ok((pattern, next_idx))
}

fn count_unescaped_brace_delta(input: &str) -> isize {
    let mut delta = 0_isize;
    let mut escaped = false;
    let mut in_string = false;
    for ch in input.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if delta > 0 && ch == '"' {
            in_string = !in_string;
            continue;
        }
        if in_string {
            continue;
        }
        match ch {
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn parse_pattern(input: &str, line: usize) -> Result<MessagePattern, FtlParseError> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let chars: Vec<char> = input.chars().collect();
    let mut pos = 0;

    while pos < chars.len() {
        let ch = chars[pos];
        if ch == '\\' && pos + 1 < chars.len() {
            let next = chars[pos + 1];
            if matches!(next, '{' | '}' | '\\') {
                text.push(next);
                pos += 2;
                continue;
            }
        }
        if ch == '{' {
            flush_text(&mut text, &mut parts);
            let (expr, end_pos) = extract_brace_body(&chars, pos, line)?;
            parts.push(parse_placeable(&expr, line)?);
            pos = end_pos;
            continue;
        }
        if ch == '}' {
            return Err(FtlParseError::new(line, "unexpected '}' in pattern"));
        }
        text.push(ch);
        pos += 1;
    }

    flush_text(&mut text, &mut parts);
    Ok(MessagePattern::new(parts))
}

fn flush_text(text: &mut String, parts: &mut Vec<PatternPart>) {
    if !text.is_empty() {
        parts.push(PatternPart::Text(core::mem::take(text)));
    }
}

fn extract_brace_body(chars: &[char], open: usize, line: usize) -> Result<(String, usize), FtlParseError> {
    let mut depth = 1_usize;
    let mut in_string = false;
    let mut pos = open + 1;
    let mut body = String::new();

    while pos < chars.len() {
        let ch = chars[pos];
        if ch == '\\' && pos + 1 < chars.len() {
            body.push(ch);
            body.push(chars[pos + 1]);
            pos += 2;
            continue;
        }
        if ch == '"' {
            in_string = !in_string;
            body.push(ch);
            pos += 1;
            continue;
        }
        if !in_string {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    return Ok((body, pos + 1));
                }
            }
        }
        body.push(ch);
        pos += 1;
    }

    Err(FtlParseError::new(line, "unclosed '{' placeable"))
}

fn parse_placeable(raw_body: &str, line: usize) -> Result<PatternPart, FtlParseError> {
    let body = raw_body.trim();
    if body.is_empty() {
        return Err(FtlParseError::new(line, "empty placeable '{}'"));
    }
    if let Some(arrow_pos) = find_top_level_arrow(body) {
        let selector = body[..arrow_pos].trim();
        let var = selector
            .strip_prefix('$')
            .ok_or_else(|| FtlParseError::new(line, "select expression requires a '$var' selector"))?;
        validate_identifier(var, line, "variable")?;
        let variants_src = body[arrow_pos + 2..].trim();
        let variants = parse_select_variants(variants_src, line)?;
        return Ok(PatternPart::Select {
            var: var.to_owned(),
            variants,
        });
    }
    if let Some(var) = body.strip_prefix('$') {
        validate_identifier(var, line, "variable")?;
        return Ok(PatternPart::Var(var.to_owned()));
    }
    if let Some(term) = body.strip_prefix('-') {
        validate_message_key(term, line)?;
        return Ok(PatternPart::TermRef(term.to_owned()));
    }
    if body.starts_with('"') {
        return Ok(PatternPart::Text(parse_string_literal(body, line)?));
    }
    validate_message_key(body, line)?;
    Ok(PatternPart::MessageRef(body.to_owned()))
}

fn parse_string_literal(literal: &str, line: usize) -> Result<String, FtlParseError> {
    let inner = literal
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| FtlParseError::new(line, "unclosed string literal in placeable"))?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('u') => out.push(parse_unicode_escape(&mut chars, 4, line)?),
            Some('U') => out.push(parse_unicode_escape(&mut chars, 6, line)?),
            Some(other) => {
                return Err(FtlParseError::new(
                    line,
                    format!("unsupported escape sequence '\\{other}' in string literal"),
                ));
            }
            None => return Err(FtlParseError::new(line, "trailing '\\' in string literal")),
        }
    }
    Ok(out)
}

fn parse_unicode_escape(
    chars: &mut core::str::Chars<'_>,
    digits: usize,
    line: usize,
) -> Result<char, FtlParseError> {
    let mut hex = String::with_capacity(digits);
    for _ in 0..digits {
        let Some(d) = chars.next() else {
            return Err(FtlParseError::new(
                line,
                format!("incomplete unicode escape (expected {digits} hex digits)"),
            ));
        };
        hex.push(d);
    }
    let code = u32::from_str_radix(&hex, 16).map_err(|_| {
        FtlParseError::new(line, format!("invalid hex digits '{hex}' in unicode escape"))
    })?;
    char::from_u32(code).ok_or_else(|| {
        FtlParseError::new(
            line,
            format!("unicode code point U+{hex} is not a valid scalar value"),
        )
    })
}

fn find_top_level_arrow(body: &str) -> Option<usize> {
    let bytes = body.as_bytes();
    let mut depth = 0_usize;
    let mut i = 0;
    while i + 1 < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b'-' if depth == 0 && bytes[i + 1] == b'>' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_select_variants(input: &str, line: usize) -> Result<Vec<SelectVariant>, FtlParseError> {
    let mut variants = Vec::new();
    let mut seen_keys = BTreeSet::new();
    let mut default_count = 0_usize;
    let chars: Vec<char> = input.chars().collect();
    let mut pos = 0;

    while pos < chars.len() {
        while pos < chars.len() && chars[pos].is_whitespace() {
            pos += 1;
        }
        if pos >= chars.len() {
            break;
        }
        let is_default = if chars[pos] == '*' {
            pos += 1;
            true
        } else {
            false
        };
        if pos >= chars.len() || chars[pos] != '[' {
            return Err(FtlParseError::new(
                line,
                "expected '[variant]' header in select expression",
            ));
        }
        let (key, after_key) = parse_variant_key(&chars, pos, line)?;
        if !seen_keys.insert(key.clone()) {
            return Err(FtlParseError::new(
                line,
                format!("duplicate select variant key '{key}'"),
            ));
        }
        if is_default {
            default_count += 1;
        }
        let (raw_value, next_pos) = read_variant_value(&chars, after_key);
        let pattern = parse_pattern(raw_value.trim(), line)?;
        variants.push(SelectVariant {
            key,
            is_default,
            pattern,
        });
        pos = next_pos;
    }

    if variants.is_empty() {
        return Err(FtlParseError::new(
            line,
            "select expression must define at least one variant",
        ));
    }
    if default_count != 1 {
        return Err(FtlParseError::new(
            line,
            "select expression must define exactly one default '*[...]' variant",
        ));
    }
    Ok(variants)
}

fn parse_variant_key(chars: &[char], open: usize, line: usize) -> Result<(String, usize), FtlParseError> {
    let mut pos = open + 1;
    let mut key = String::new();
    while pos < chars.len() && chars[pos] != ']' {
        key.push(chars[pos]);
        pos += 1;
    }
    if pos >= chars.len() {
        return Err(FtlParseError::new(line, "unclosed '[' in select variant key"));
    }
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(FtlParseError::new(line, "select variant key cannot be empty"));
    }
    Ok((trimmed.to_owned(), pos + 1))
}

fn read_variant_value(chars: &[char], start: usize) -> (String, usize) {
    let mut pos = start;
    let mut depth = 0_usize;
    let mut out = String::new();

    while pos < chars.len() {
        let ch = chars[pos];
        if ch == '\\' && pos + 1 < chars.len() && matches!(chars[pos + 1], '{' | '}' | '\\') {
            out.push(ch);
            out.push(chars[pos + 1]);
            pos += 2;
            continue;
        }
        if ch == '{' {
            depth += 1;
            out.push(ch);
            pos += 1;
            continue;
        }
        if ch == '}' {
            depth = depth.saturating_sub(1);
            out.push(ch);
            pos += 1;
            continue;
        }
        if depth == 0 && (ch == '\n' || ch == '\r') {
            // Stop before the next variant header line.
            let mut look = pos;
            while look < chars.len() && chars[look].is_whitespace() {
                look += 1;
            }
            if look >= chars.len() || chars[look] == '[' || chars[look] == '*' {
                return (out, look);
            }
        }
        out.push(ch);
        pos += 1;
    }

    (out, pos)
}

fn validate_identifier(name: &str, line: usize, kind: &str) -> Result<(), FtlParseError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(FtlParseError::new(line, format!("{kind} name cannot be empty")));
    };
    if !first.is_ascii_alphabetic() {
        return Err(FtlParseError::new(
            line,
            format!("{kind} name '{name}' must start with an ASCII letter"),
        ));
    }
    if !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
        return Err(FtlParseError::new(
            line,
            format!("{kind} name '{name}' contains invalid characters"),
        ));
    }
    Ok(())
}
