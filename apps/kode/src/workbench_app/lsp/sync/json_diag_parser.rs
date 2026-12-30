// @author kongweiguang
#![deny(unsafe_code)]

//! Recursive-descent JSON and JSONC syntax + duplicate-key parser with error recovery.

use std::collections::HashSet;

use super::{JSON_CODE_DUPLICATE_KEY, JSON_CODE_SYNTAX_ERROR, JsonFlavor, RawJsonDiag};

/// Maximum diagnostics emitted per JSON/JSONC document to keep the UI responsive.
const MAX_JSON_DIAGNOSTICS: usize = 64;
/// Maximum nesting depth guarding against stack overflow on hostile inputs.
const MAX_JSON_DEPTH: usize = 256;

pub(super) struct JsonDiagParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    flavor: JsonFlavor,
    pub(super) diags: Vec<RawJsonDiag>,
}

impl<'a> JsonDiagParser<'a> {
    pub(super) fn new(src: &'a str, flavor: JsonFlavor) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            flavor,
            diags: Vec::new(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn push_error(&mut self, start: usize, end: usize, message: impl Into<String>) {
        if self.diags.len() < MAX_JSON_DIAGNOSTICS {
            self.diags.push(RawJsonDiag {
                start_byte: start,
                end_byte: end.max(start),
                severity: 1,
                code: JSON_CODE_SYNTAX_ERROR,
                message: message.into(),
            });
        }
    }

    fn push_warning(&mut self, start: usize, end: usize, code: &'static str, message: String) {
        if self.diags.len() < MAX_JSON_DIAGNOSTICS {
            self.diags.push(RawJsonDiag {
                start_byte: start,
                end_byte: end.max(start),
                severity: 2,
                code,
                message,
            });
        }
    }

    fn skip_ws_and_comments(&mut self) {
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                b'/' if self.flavor == JsonFlavor::Jsonc => match self.bytes.get(self.pos + 1) {
                    Some(b'/') => {
                        self.pos += 2;
                        while self.peek().is_some_and(|c| c != b'\n') {
                            self.pos += 1;
                        }
                    }
                    Some(b'*') => {
                        let start = self.pos;
                        self.pos += 2;
                        let mut closed = false;
                        while self.pos + 1 < self.bytes.len() {
                            if self.bytes[self.pos] == b'*' && self.bytes[self.pos + 1] == b'/' {
                                self.pos += 2;
                                closed = true;
                                break;
                            }
                            self.pos += 1;
                        }
                        if !closed {
                            self.pos = self.bytes.len();
                            self.push_error(start, start + 2, "Unterminated block comment");
                        }
                    }
                    _ => break,
                },
                _ => break,
            }
        }
    }

    pub(super) fn parse_document(&mut self) {
        self.skip_ws_and_comments();
        if self.peek().is_none() {
            return;
        }
        self.parse_value(0);
        self.skip_ws_and_comments();
        if self.peek().is_some() {
            let start = self.pos;
            let end = self.consume_unexpected_token();
            self.push_error(start, end, "Unexpected trailing token");
        }
    }

    fn parse_value(&mut self, depth: usize) {
        self.skip_ws_and_comments();
        if depth >= MAX_JSON_DEPTH {
            let start = self.pos;
            self.pos = self.bytes.len();
            self.push_error(start, start, "Maximum JSON nesting depth exceeded");
            return;
        }
        match self.peek() {
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'"') => {
                let _ = self.parse_string();
            }
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(b't') => self.parse_literal(b"true"),
            Some(b'f') => self.parse_literal(b"false"),
            Some(b'n') => self.parse_literal(b"null"),
            Some(_) => {
                let start = self.pos;
                let end = self.consume_unexpected_token();
                let snippet = self.src.get(start..end).unwrap_or("");
                self.push_error(start, end, format!("Unexpected token '{snippet}'"));
            }
            None => self.push_error(self.pos, self.pos, "Unexpected end of JSON input"),
        }
    }

    fn parse_object(&mut self, depth: usize) {
        let open_pos = self.pos;
        self.pos += 1;
        let mut seen_keys: HashSet<String> = HashSet::new();
        self.skip_ws_and_comments();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return;
        }
        loop {
            self.skip_ws_and_comments();
            let Some(b) = self.peek() else {
                self.push_error(open_pos, open_pos + 1, "Unclosed object '{'");
                return;
            };
            if b == b'}' {
                self.pos += 1;
                return;
            }
            if b != b'"' {
                let start = self.pos;
                let end = self.consume_unexpected_token();
                self.push_error(start, end, "Expected property name in double quotes");
                if self.peek() == Some(b',') {
                    self.pos += 1;
                }
                continue;
            }
            self.parse_object_member(&mut seen_keys, depth);
            if !self.advance_object_separator(open_pos) {
                return;
            }
        }
    }

    fn parse_object_member(&mut self, seen_keys: &mut HashSet<String>, depth: usize) {
        let key_start = self.pos;
        let key_text = self.parse_string();
        let key_end = self.pos;
        if let Some(key) = key_text
            && !seen_keys.insert(key.clone())
        {
            self.push_warning(
                key_start,
                key_end,
                JSON_CODE_DUPLICATE_KEY,
                format!("Duplicate object key \"{key}\""),
            );
        }
        self.skip_ws_and_comments();
        if self.peek() == Some(b':') {
            self.pos += 1;
            self.parse_value(depth);
            return;
        }
        let err_pos = self.pos;
        self.push_error(err_pos, err_pos, "Expected ':' after object property key");
        if matches!(
            self.peek(),
            Some(b'{' | b'[' | b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n')
        ) {
            self.parse_value(depth);
        }
    }

    fn advance_object_separator(&mut self, open_pos: usize) -> bool {
        self.skip_ws_and_comments();
        match self.peek() {
            Some(b',') => {
                let comma_pos = self.pos;
                self.pos += 1;
                self.skip_ws_and_comments();
                if self.peek() == Some(b'}') {
                    if self.flavor == JsonFlavor::Strict {
                        self.push_error(
                            comma_pos,
                            comma_pos + 1,
                            "Trailing comma is not allowed in JSON",
                        );
                    }
                    self.pos += 1;
                    return false;
                }
                true
            }
            Some(b'}') => {
                self.pos += 1;
                false
            }
            Some(b'"') => {
                self.push_error(self.pos, self.pos, "Expected ',' or '}' in object");
                true
            }
            Some(_) => {
                let start = self.pos;
                let end = self.consume_unexpected_token();
                self.push_error(start, end, "Expected ',' or '}' in object");
                true
            }
            None => {
                self.push_error(open_pos, open_pos + 1, "Unclosed object '{'");
                false
            }
        }
    }

    fn parse_array(&mut self, depth: usize) {
        let open_pos = self.pos;
        self.pos += 1;
        self.skip_ws_and_comments();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return;
        }
        loop {
            self.skip_ws_and_comments();
            let Some(b) = self.peek() else {
                self.push_error(open_pos, open_pos + 1, "Unclosed array '['");
                return;
            };
            if b == b']' {
                self.pos += 1;
                return;
            }
            self.parse_value(depth);
            self.skip_ws_and_comments();
            match self.peek() {
                Some(b',') => {
                    let comma_pos = self.pos;
                    self.pos += 1;
                    self.skip_ws_and_comments();
                    if self.peek() == Some(b']') {
                        if self.flavor == JsonFlavor::Strict {
                            self.push_error(
                                comma_pos,
                                comma_pos + 1,
                                "Trailing comma is not allowed in JSON",
                            );
                        }
                        self.pos += 1;
                        return;
                    }
                }
                Some(b']') => {
                    self.pos += 1;
                    return;
                }
                Some(_) => self.push_error(self.pos, self.pos, "Expected ',' or ']' in array"),
                None => {
                    self.push_error(open_pos, open_pos + 1, "Unclosed array '['");
                    return;
                }
            }
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        let mut seg_start = self.pos;
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    if let Some(seg) = self.src.get(seg_start..self.pos) {
                        out.push_str(seg);
                    }
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    if let Some(seg) = self.src.get(seg_start..self.pos) {
                        out.push_str(seg);
                    }
                    let esc_start = self.pos;
                    self.pos += 1;
                    match self.peek() {
                        Some(c @ (b'"' | b'\\' | b'/')) => {
                            out.push(c as char);
                            self.pos += 1;
                        }
                        Some(b'b') => { out.push('\u{0008}'); self.pos += 1; }
                        Some(b'f') => { out.push('\u{000C}'); self.pos += 1; }
                        Some(b'n') => { out.push('\n'); self.pos += 1; }
                        Some(b'r') => { out.push('\r'); self.pos += 1; }
                        Some(b't') => { out.push('\t'); self.pos += 1; }
                        Some(b'u') => {
                            self.pos += 1;
                            let hex = self
                                .src
                                .get(self.pos..self.pos.saturating_add(4))
                                .filter(|s| s.bytes().all(|x| x.is_ascii_hexdigit()))
                                .and_then(|s| u32::from_str_radix(s, 16).ok());
                            if let Some(code) = hex {
                                self.pos += 4;
                                if let Some(ch) = char::from_u32(code) {
                                    out.push(ch);
                                }
                            } else {
                                self.push_error(
                                    esc_start,
                                    self.pos.min(self.bytes.len()),
                                    "Invalid Unicode escape sequence",
                                );
                            }
                        }
                        Some(_) => {
                            self.pos += 1;
                            self.push_error(esc_start, self.pos, "Invalid escape sequence");
                        }
                        None => {
                            self.push_error(start, self.pos, "Unterminated string literal");
                            return None;
                        }
                    }
                    seg_start = self.pos;
                }
                b'\n' | b'\r' => {
                    self.push_error(start, self.pos, "Unterminated string literal");
                    return None;
                }
                0x00..=0x1F => {
                    self.push_error(
                        self.pos,
                        self.pos + 1,
                        "Unescaped control character in string",
                    );
                    self.pos += 1;
                }
                _ => self.pos += 1,
            }
        }
        self.push_error(start, self.pos, "Unterminated string literal");
        None
    }

    fn parse_number(&mut self) {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.pos += 1;
                    }
                    self.push_error(start, self.pos, "Invalid number literal: leading zero");
                    return;
                }
            }
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => {
                self.push_error(start, self.pos, "Invalid number literal");
                return;
            }
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.push_error(
                    start,
                    self.pos,
                    "Invalid number literal: expected digits after '.'",
                );
                return;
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
                self.push_error(start, self.pos, "Invalid number literal: incomplete exponent");
                return;
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
    }

    fn parse_literal(&mut self, expected: &[u8]) {
        let start = self.pos;
        if self
            .bytes
            .get(start..start.saturating_add(expected.len()))
            .is_some_and(|slice| slice == expected)
        {
            self.pos += expected.len();
            if self
                .peek()
                .is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_')
            {
                return;
            }
        }
        let end = self.consume_unexpected_token();
        let snippet = self.src.get(start..end).unwrap_or("");
        self.push_error(start, end, format!("Unexpected token '{snippet}'"));
    }

    fn consume_unexpected_token(&mut self) -> usize {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b',' | b'}' | b']' | b':' | b'"') {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start && self.pos < self.bytes.len() {
            let step = self
                .src
                .get(self.pos..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
            self.pos = (self.pos + step).min(self.bytes.len());
        }
        self.pos
    }
}
