// @author kongweiguang
#![deny(unsafe_code)]

//! Clean zero-dependency TOML subset parser tailored for `plugin.toml` manifests.
//!
//! Supports top-level keys, `[section]`, `[[array_of_tables]]`, `#` comments, basic/literal
//! strings, booleans, signed integers, and single- or multi-line string arrays.

use std::collections::BTreeMap;

use super::types::{MAX_PLUGIN_MANIFEST_BYTES, PluginManifestError};

/// Maximum number of table entries permitted in one manifest to bound memory.
const MAX_ARRAY_TABLES: usize = 256;

/// Parsed TOML value supported by plugin manifests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TomlValue {
    String(String),
    Bool(bool),
    Int(i64),
    Array(Vec<Self>),
    Table(BTreeMap<String, Self>),
}

impl TomlValue {
    /// Returns the string contents when this value is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns the boolean when this value is a bool.
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns the integer when this value is an int.
    #[must_use]
    pub const fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns the slice when this value is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    /// Returns the map when this value is a table.
    #[must_use]
    pub const fn as_table(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Table(map) => Some(map),
            _ => None,
        }
    }

    /// Looks up a child key when this value is a table.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_table().and_then(|map| map.get(key))
    }
}

/// One resolved path step pointing into either a map entry or a specific array-of-tables element.
#[derive(Clone, Debug)]
enum PathStep {
    Key(String),
    ArrayIndex(String, usize),
}

/// Active insertion target inside the root TOML table.
#[derive(Clone, Debug)]
struct Cursor(Vec<PathStep>);

impl Cursor {
    const fn root() -> Self {
        Self(Vec::new())
    }
}

/// Parses a `plugin.toml` source string after stripping an optional UTF-8 BOM.
pub fn parse_toml(raw: &str) -> Result<BTreeMap<String, TomlValue>, PluginManifestError> {
    let source = crate::decode_text_input(raw);
    if source.len() > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(PluginManifestError::SizeLimitExceeded {
            bytes: source.len(),
            limit: MAX_PLUGIN_MANIFEST_BYTES,
        });
    }
    let mut root: BTreeMap<String, TomlValue> = BTreeMap::new();
    let mut cursor = Cursor::root();
    let lines: Vec<&str> = source.lines().collect();
    let mut idx = 0_usize;

    while idx < lines.len() {
        let stripped = strip_inline_comment(lines[idx]).trim();
        let line_no = idx + 1;
        idx += 1;
        if stripped.is_empty() {
            continue;
        }
        if let Some(inner) = stripped.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            let path = parse_header_path(inner, line_no)?;
            cursor = Cursor(push_array_table(&mut root, &path, line_no)?);
            continue;
        }
        if let Some(inner) = stripped.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let path = parse_header_path(inner, line_no)?;
            cursor = Cursor(ensure_table_path(&mut root, &path, line_no)?);
            continue;
        }
        let Some((raw_key, raw_val)) = stripped.split_once('=') else {
            return Err(PluginManifestError::ParseError(format!(
                "line {line_no}: expected `key = value` or section header"
            )));
        };
        let key = raw_key.trim().trim_matches('"').trim_matches('\'');
        if key.is_empty() {
            return Err(PluginManifestError::ParseError(format!(
                "line {line_no}: empty key name"
            )));
        }
        let val_start = raw_val.trim();
        let value = if val_start.starts_with('[') && !has_balanced_brackets(val_start) {
            let mut combined = val_start.to_owned();
            while idx < lines.len() && !has_balanced_brackets(&combined) {
                let cont = strip_inline_comment(lines[idx]).trim();
                idx += 1;
                if !cont.is_empty() {
                    combined.push(' ');
                    combined.push_str(cont);
                }
            }
            parse_value(&combined, line_no)?
        } else {
            parse_value(val_start, line_no)?
        };
        let target = target_table_mut(&mut root, &cursor, line_no)?;
        target.insert(key.to_owned(), value);
    }
    Ok(root)
}

fn parse_header_path(inner: &str, line_no: usize) -> Result<Vec<String>, PluginManifestError> {
    let parts: Vec<String> = inner
        .split('.')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_owned())
        .collect();
    if parts.is_empty() || parts.iter().any(String::is_empty) {
        return Err(PluginManifestError::ParseError(format!(
            "line {line_no}: invalid section header `{inner}`"
        )));
    }
    Ok(parts)
}

/// Descends through `prefix`, attaching to the most recent element when crossing an array-of-tables.
fn descend_parent_path<'a>(
    root: &'a mut BTreeMap<String, TomlValue>,
    prefix: &[String],
    line_no: usize,
) -> Result<(&'a mut BTreeMap<String, TomlValue>, Vec<PathStep>), PluginManifestError> {
    let mut cur = root;
    let mut steps = Vec::with_capacity(prefix.len() + 1);
    for seg in prefix {
        let entry = cur
            .entry(seg.clone())
            .or_insert_with(|| TomlValue::Table(BTreeMap::new()));
        match entry {
            TomlValue::Table(map) => {
                steps.push(PathStep::Key(seg.clone()));
                cur = map;
            }
            TomlValue::Array(items) => {
                let last_idx = items.len().checked_sub(1).ok_or_else(|| {
                    PluginManifestError::ParseError(format!(
                        "line {line_no}: array `{seg}` has no parent table entry"
                    ))
                })?;
                match items.get_mut(last_idx) {
                    Some(TomlValue::Table(map)) => {
                        steps.push(PathStep::ArrayIndex(seg.clone(), last_idx));
                        cur = map;
                    }
                    _ => {
                        return Err(PluginManifestError::ParseError(format!(
                            "line {line_no}: array `{seg}` does not contain tables"
                        )));
                    }
                }
            }
            _ => {
                return Err(PluginManifestError::ParseError(format!(
                    "line {line_no}: path segment `{seg}` is not a table"
                )));
            }
        }
    }
    Ok((cur, steps))
}

fn ensure_table_path(
    root: &mut BTreeMap<String, TomlValue>,
    path: &[String],
    line_no: usize,
) -> Result<Vec<PathStep>, PluginManifestError> {
    descend_parent_path(root, path, line_no).map(|(_, steps)| steps)
}

fn push_array_table(
    root: &mut BTreeMap<String, TomlValue>,
    path: &[String],
    line_no: usize,
) -> Result<Vec<PathStep>, PluginManifestError> {
    let (last, prefix) = path.split_last().ok_or_else(|| {
        PluginManifestError::ParseError(format!("line {line_no}: empty array table header"))
    })?;
    let (cur, mut steps) = descend_parent_path(root, prefix, line_no)?;
    let arr_entry = cur
        .entry(last.clone())
        .or_insert_with(|| TomlValue::Array(Vec::new()));
    let TomlValue::Array(items) = arr_entry else {
        return Err(PluginManifestError::ParseError(format!(
            "line {line_no}: `{last}` is already defined as a non-array"
        )));
    };
    if items.len() >= MAX_ARRAY_TABLES {
        return Err(PluginManifestError::ParseError(format!(
            "line {line_no}: exceeded maximum array-of-tables limit ({MAX_ARRAY_TABLES})"
        )));
    }
    let new_idx = items.len();
    items.push(TomlValue::Table(BTreeMap::new()));
    steps.push(PathStep::ArrayIndex(last.clone(), new_idx));
    Ok(steps)
}

fn target_table_mut<'a>(
    root: &'a mut BTreeMap<String, TomlValue>,
    cursor: &Cursor,
    line_no: usize,
) -> Result<&'a mut BTreeMap<String, TomlValue>, PluginManifestError> {
    let mut cur = root;
    for step in &cursor.0 {
        match step {
            PathStep::Key(seg) => match cur.get_mut(seg) {
                Some(TomlValue::Table(map)) => cur = map,
                _ => {
                    return Err(PluginManifestError::ParseError(format!(
                        "line {line_no}: table `{seg}` missing"
                    )));
                }
            },
            PathStep::ArrayIndex(seg, index) => match cur.get_mut(seg) {
                Some(TomlValue::Array(items)) => match items.get_mut(*index) {
                    Some(TomlValue::Table(map)) => cur = map,
                    _ => {
                        return Err(PluginManifestError::ParseError(format!(
                            "line {line_no}: array table index missing"
                        )));
                    }
                },
                _ => {
                    return Err(PluginManifestError::ParseError(format!(
                        "line {line_no}: array table `{seg}` missing"
                    )));
                }
            },
        }
    }
    Ok(cur)
}

fn parse_value(raw: &str, line_no: usize) -> Result<TomlValue, PluginManifestError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PluginManifestError::ParseError(format!(
            "line {line_no}: missing value"
        )));
    }
    if trimmed == "true" {
        return Ok(TomlValue::Bool(true));
    }
    if trimmed == "false" {
        return Ok(TomlValue::Bool(false));
    }
    if trimmed.starts_with('"') {
        return parse_basic_string(trimmed, line_no).map(TomlValue::String);
    }
    if trimmed.starts_with('\'') {
        return parse_literal_string(trimmed, line_no).map(TomlValue::String);
    }
    if trimmed.starts_with('[') {
        return parse_array(trimmed, line_no);
    }
    let normalized = trimmed.replace('_', "");
    if let Ok(num) = normalized.parse::<i64>() {
        return Ok(TomlValue::Int(num));
    }
    Err(PluginManifestError::ParseError(format!(
        "line {line_no}: unsupported value `{trimmed}`"
    )))
}

fn parse_basic_string(raw: &str, line_no: usize) -> Result<String, PluginManifestError> {
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| {
            PluginManifestError::ParseError(format!("line {line_no}: unterminated string"))
        })?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    return Err(PluginManifestError::ParseError(format!(
                        "line {line_no}: unsupported escape `\\{other}`"
                    )));
                }
                None => {
                    return Err(PluginManifestError::ParseError(format!(
                        "line {line_no}: trailing backslash in string"
                    )));
                }
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn parse_literal_string(raw: &str, line_no: usize) -> Result<String, PluginManifestError> {
    raw.strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .map(str::to_owned)
        .ok_or_else(|| {
            PluginManifestError::ParseError(format!("line {line_no}: unterminated literal string"))
        })
}

fn parse_array(raw: &str, line_no: usize) -> Result<TomlValue, PluginManifestError> {
    let inner = raw
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| {
            PluginManifestError::ParseError(format!("line {line_no}: unterminated array"))
        })?;
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    let mut depth = 0_usize;

    for ch in inner.chars() {
        if in_basic {
            current.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_basic = false;
            }
            continue;
        }
        if in_literal {
            current.push(ch);
            if ch == '\'' {
                in_literal = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_basic = true;
                current.push(ch);
            }
            '\'' => {
                in_literal = true;
                current.push(ch);
            }
            '[' => {
                depth += 1;
                current.push(ch);
            }
            ']' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' if depth == 0 => {
                let piece = current.trim();
                if !piece.is_empty() {
                    items.push(parse_value(piece, line_no)?);
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    let tail = current.trim();
    if !tail.is_empty() {
        items.push(parse_value(tail, line_no)?);
    }
    Ok(TomlValue::Array(items))
}

fn strip_inline_comment(line: &str) -> &str {
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_basic {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_basic = false;
            }
            continue;
        }
        if in_literal {
            if ch == '\'' {
                in_literal = false;
            }
            continue;
        }
        match ch {
            '"' => in_basic = true,
            '\'' => in_literal = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn has_balanced_brackets(raw: &str) -> bool {
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    let mut depth = 0_i32;
    for ch in raw.chars() {
        if in_basic {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_basic = false;
            }
            continue;
        }
        if in_literal {
            if ch == '\'' {
                in_literal = false;
            }
            continue;
        }
        match ch {
            '"' => in_basic = true,
            '\'' => in_literal = true,
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
    }
    !in_basic && !in_literal && depth == 0
}

#[cfg(test)]
#[path = "toml_tests.rs"]
mod tests;
