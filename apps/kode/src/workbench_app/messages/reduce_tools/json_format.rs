// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency strict JSON pretty-formatter preserving key order and exact numeric/escape text.

/// Maximum input size formatted in-process on the UI thread (`4 MiB`).
pub(crate) const MAX_BUILTIN_JSON_FORMAT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum nesting depth guarding against stack overflow on hostile inputs.
const MAX_FORMAT_DEPTH: usize = 256;

/// Returns `true` when `path` uses a strict `.json` extension (case-insensitive).
#[must_use]
pub(crate) fn is_strict_json_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
}

/// Pretty-formats valid RFC 8259 JSON using `tab_size` spaces per indentation level.
///
/// Preserves object key ordering, raw numeric spellings (`1.00`, `1e10`, large integers), and
/// original string escape sequences. Empty containers stay compact (`{}`, `[]`).
pub(crate) fn pretty_format_json(source: &str, tab_size: usize) -> Result<String, String> {
    if source.len() > MAX_BUILTIN_JSON_FORMAT_BYTES {
        return Err("JSON file is too large for built-in formatter (limit 4 MiB)".to_owned());
    }
    if source.trim().is_empty() {
        return Ok(String::new());
    }
    let indent_width = tab_size.clamp(1, 8);
    let mut fmt = JsonPrettyFormatter::new(source, indent_width);
    fmt.skip_ws();
    fmt.format_value(0)?;
    fmt.skip_ws();
    if fmt.peek().is_some() {
        return Err(fmt.error_at(fmt.pos, "Unexpected trailing token"));
    }
    fmt.out.push('\n');
    Ok(fmt.out)
}

struct JsonPrettyFormatter<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    indent: usize,
    out: String,
}

impl<'a> JsonPrettyFormatter<'a> {
    fn new(src: &'a str, indent: usize) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            indent,
            out: String::with_capacity(src.len().saturating_add(src.len() / 2)),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn push_indent(&mut self, depth: usize) {
        for _ in 0..depth.saturating_mul(self.indent) {
            self.out.push(' ');
        }
    }

    fn error_at(&self, byte_pos: usize, message: &str) -> String {
        let clamped = byte_pos.min(self.bytes.len());
        let mut line = 1_usize;
        let mut col = 1_usize;
        for &b in &self.bytes[..clamped] {
            if b == b'\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        format!("Invalid JSON at line {line}, column {col}: {message}")
    }

    fn format_value(&mut self, depth: usize) -> Result<(), String> {
        if depth >= MAX_FORMAT_DEPTH {
            return Err(self.error_at(self.pos, "Maximum JSON nesting depth exceeded"));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.format_object(depth),
            Some(b'[') => self.format_array(depth),
            Some(b'"') => self.copy_string(),
            Some(b'-' | b'0'..=b'9') => self.copy_number(),
            Some(b't') => self.copy_literal(b"true"),
            Some(b'f') => self.copy_literal(b"false"),
            Some(b'n') => self.copy_literal(b"null"),
            Some(_) => Err(self.error_at(self.pos, "Unexpected token")),
            None => Err(self.error_at(self.pos, "Unexpected end of JSON input")),
        }
    }

    fn format_object(&mut self, depth: usize) -> Result<(), String> {
        let open = self.pos;
        self.pos += 1; // '{'
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.out.push_str("{}");
            return Ok(());
        }
        self.out.push('{');
        let mut first = true;
        loop {
            self.skip_ws();
            let Some(b) = self.peek() else {
                return Err(self.error_at(open, "Unclosed object '{'"));
            };
            if b == b'}' {
                if !first {
                    return Err(self.error_at(self.pos.saturating_sub(1), "Trailing comma is not allowed in JSON"));
                }
                self.pos += 1;
                self.out.push('}');
                return Ok(());
            }
            if b != b'"' {
                return Err(self.error_at(self.pos, "Expected property name in double quotes"));
            }
            if !first {
                self.out.push(',');
            }
            first = false;
            self.out.push('\n');
            self.push_indent(depth + 1);
            self.copy_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.error_at(self.pos, "Expected ':' after object property key"));
            }
            self.pos += 1;
            self.out.push_str(": ");
            self.format_value(depth + 1)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    let comma = self.pos;
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some(b'}') {
                        return Err(self.error_at(comma, "Trailing comma is not allowed in JSON"));
                    }
                }
                Some(b'}') => {
                    self.pos += 1;
                    self.out.push('\n');
                    self.push_indent(depth);
                    self.out.push('}');
                    return Ok(());
                }
                Some(_) => {
                    return Err(self.error_at(self.pos, "Expected ',' or '}' in object"));
                }
                None => return Err(self.error_at(open, "Unclosed object '{'")),
            }
        }
    }

    fn format_array(&mut self, depth: usize) -> Result<(), String> {
        let open = self.pos;
        self.pos += 1; // '['
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.out.push_str("[]");
            return Ok(());
        }
        self.out.push('[');
        let mut first = true;
        loop {
            self.skip_ws();
            let Some(b) = self.peek() else {
                return Err(self.error_at(open, "Unclosed array '['"));
            };
            if b == b']' {
                if !first {
                    return Err(self.error_at(self.pos.saturating_sub(1), "Trailing comma is not allowed in JSON"));
                }
                self.pos += 1;
                self.out.push(']');
                return Ok(());
            }
            if !first {
                self.out.push(',');
            }
            first = false;
            self.out.push('\n');
            self.push_indent(depth + 1);
            self.format_value(depth + 1)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    let comma = self.pos;
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some(b']') {
                        return Err(self.error_at(comma, "Trailing comma is not allowed in JSON"));
                    }
                }
                Some(b']') => {
                    self.pos += 1;
                    self.out.push('\n');
                    self.push_indent(depth);
                    self.out.push(']');
                    return Ok(());
                }
                Some(_) => {
                    return Err(self.error_at(self.pos, "Expected ',' or ']' in array"));
                }
                None => return Err(self.error_at(open, "Unclosed array '['")),
            }
        }
    }

    fn copy_string(&mut self) -> Result<(), String> {
        let start = self.pos;
        self.pos += 1; // opening '"'
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    let raw = self
                        .src
                        .get(start..self.pos)
                        .ok_or_else(|| self.error_at(start, "Invalid UTF-8 in string"))?;
                    self.out.push_str(raw);
                    return Ok(());
                }
                b'\\' => {
                    let esc = self.pos;
                    self.pos += 1;
                    match self.peek() {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                            self.pos += 1;
                        }
                        Some(b'u') => {
                            self.pos += 1;
                            let ok = self
                                .src
                                .get(self.pos..self.pos.saturating_add(4))
                                .is_some_and(|s| s.bytes().all(|c| c.is_ascii_hexdigit()));
                            if !ok {
                                return Err(self.error_at(esc, "Invalid Unicode escape sequence"));
                            }
                            self.pos += 4;
                        }
                        _ => return Err(self.error_at(esc, "Invalid escape sequence")),
                    }
                }
                0x00..=0x1F => {
                    return Err(self.error_at(self.pos, "Unescaped control character in string"));
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        Err(self.error_at(start, "Unterminated string literal"))
    }

    fn copy_number(&mut self) -> Result<(), String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    return Err(self.error_at(start, "Invalid number literal: leading zero"));
                }
            }
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error_at(start, "Invalid number literal")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(self.error_at(start, "Invalid number literal: expected digits after '.'"));
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(self.error_at(start, "Invalid number literal: incomplete exponent"));
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let raw = self
            .src
            .get(start..self.pos)
            .ok_or_else(|| self.error_at(start, "Invalid number literal"))?;
        self.out.push_str(raw);
        Ok(())
    }

    fn copy_literal(&mut self, expected: &[u8]) -> Result<(), String> {
        let start = self.pos;
        if self
            .bytes
            .get(start..start.saturating_add(expected.len()))
            .is_some_and(|s| s == expected)
        {
            self.pos += expected.len();
            if self
                .peek()
                .is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_')
            {
                let raw = self
                    .src
                    .get(start..self.pos)
                    .ok_or_else(|| self.error_at(start, "Invalid literal"))?;
                self.out.push_str(raw);
                return Ok(());
            }
        }
        Err(self.error_at(start, "Unexpected token"))
    }
}
