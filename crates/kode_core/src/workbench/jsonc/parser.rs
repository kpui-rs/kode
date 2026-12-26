// @author kongweiguang
#![deny(unsafe_code)]

//! Recursive descent JSONC parser implementation.

use std::collections::BTreeMap;

use super::{
    JsonValue, JsonValueKind, JsoncError, JsoncErrorKind, MAX_JSONC_BYTES, MAX_JSONC_DEPTH,
};

/// Checks the byte cap before allocating syntax nodes, then requires one root value.
pub(super) fn parse(source: &str) -> Result<JsonValue, JsoncError> {
    let source = crate::decode_text_input(source);
    if source.len() > MAX_JSONC_BYTES {
        return Err(JsoncError {
            kind: JsoncErrorKind::InputTooLarge,
            line: 1,
            column: 1,
        });
    }
    let mut parser = Parser {
        source,
        offset: 0,
        line: 1,
        column: 1,
        previous_was_cr: false,
    };
    parser.skip_trivia()?;
    let value = parser.parse_value(0)?;
    parser.skip_trivia()?;
    if parser.peek().is_some() {
        return Err(parser.error(JsoncErrorKind::TrailingCharacters));
    }
    Ok(value)
}
struct Parser<'a> {
    source: &'a str,
    offset: usize,
    line: usize,
    column: usize,
    previous_was_cr: bool,
}

impl Parser<'_> {
    /// Records each token's source location while dispatching strict JSON value forms.
    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, JsoncError> {
        self.skip_trivia()?;
        let line = self.line;
        let column = self.column;
        let kind = match self.peek() {
            Some(b'n') => {
                self.consume_literal("null")?;
                JsonValueKind::Null
            }
            Some(b't') => {
                self.consume_literal("true")?;
                JsonValueKind::Bool(true)
            }
            Some(b'f') => {
                self.consume_literal("false")?;
                JsonValueKind::Bool(false)
            }
            Some(b'"') => JsonValueKind::String(self.parse_string()?),
            Some(b'[') => {
                let next_depth = self.next_depth(depth)?;
                JsonValueKind::Array(self.parse_array(next_depth)?)
            }
            Some(b'{') => {
                let next_depth = self.next_depth(depth)?;
                JsonValueKind::Object(self.parse_object(next_depth)?)
            }
            Some(b'-' | b'0'..=b'9') => JsonValueKind::Number(self.parse_number()?),
            Some(_) => return Err(self.error(JsoncErrorKind::UnexpectedToken)),
            None => return Err(self.error(JsoncErrorKind::UnexpectedEnd)),
        };
        Ok(JsonValue { kind, line, column })
    }

    /// Rejects the next container before recursion can exceed the fixed parser stack bound.
    fn next_depth(&self, depth: usize) -> Result<usize, JsoncError> {
        let next = depth.saturating_add(1);
        if next > MAX_JSONC_DEPTH {
            Err(self.error(JsoncErrorKind::DepthLimitExceeded))
        } else {
            Ok(next)
        }
    }

    /// Parses array members and accepts one trailing comma for JSONC compatibility.
    fn parse_array(&mut self, depth: usize) -> Result<Vec<JsonValue>, JsoncError> {
        self.consume_ascii(b'[')?;
        let mut values = Vec::new();
        self.skip_trivia()?;
        if self.peek() == Some(b']') {
            self.bump_ascii();
            return Ok(values);
        }
        loop {
            values.push(self.parse_value(depth)?);
            self.skip_trivia()?;
            match self.peek() {
                Some(b',') => {
                    self.bump_ascii();
                    self.skip_trivia()?;
                    if self.peek() == Some(b']') {
                        self.bump_ascii();
                        return Ok(values);
                    }
                }
                Some(b']') => {
                    self.bump_ascii();
                    return Ok(values);
                }
                Some(_) => return Err(self.error(JsoncErrorKind::UnexpectedToken)),
                None => return Err(self.error(JsoncErrorKind::UnexpectedEnd)),
            }
        }
    }

    /// Parses unique object keys so later layers never inherit ambiguous values.
    fn parse_object(&mut self, depth: usize) -> Result<BTreeMap<String, JsonValue>, JsoncError> {
        self.consume_ascii(b'{')?;
        let mut values = BTreeMap::new();
        self.skip_trivia()?;
        if self.peek() == Some(b'}') {
            self.bump_ascii();
            return Ok(values);
        }
        loop {
            if self.peek() != Some(b'"') {
                return Err(self.error(JsoncErrorKind::UnexpectedToken));
            }
            let key_line = self.line;
            let key_column = self.column;
            let key = self.parse_string()?;
            self.skip_trivia()?;
            self.consume_ascii(b':')?;
            let value = self.parse_value(depth)?;
            if values.insert(key, value).is_some() {
                return Err(JsoncError {
                    kind: JsoncErrorKind::DuplicateObjectKey,
                    line: key_line,
                    column: key_column,
                });
            }
            self.skip_trivia()?;
            match self.peek() {
                Some(b',') => {
                    self.bump_ascii();
                    self.skip_trivia()?;
                    if self.peek() == Some(b'}') {
                        self.bump_ascii();
                        return Ok(values);
                    }
                }
                Some(b'}') => {
                    self.bump_ascii();
                    return Ok(values);
                }
                Some(_) => return Err(self.error(JsoncErrorKind::UnexpectedToken)),
                None => return Err(self.error(JsoncErrorKind::UnexpectedEnd)),
            }
        }
    }

    /// Decodes one JSON string and rejects raw control characters and invalid escapes.
    fn parse_string(&mut self) -> Result<String, JsoncError> {
        self.consume_ascii(b'"')?;
        let mut value = String::new();
        loop {
            let Some(character) = self.peek_char() else {
                return Err(self.error(JsoncErrorKind::UnexpectedEnd));
            };
            match character {
                '"' => {
                    self.bump_char();
                    return Ok(value);
                }
                '\\' => value.push(self.parse_escape()?),
                character if character <= '\u{001f}' => {
                    return Err(self.error(JsoncErrorKind::InvalidString));
                }
                character => {
                    value.push(character);
                    self.bump_char();
                }
            }
        }
    }

    /// Handles short escapes separately from Unicode scalar decoding to keep cursor accounting exact.
    fn parse_escape(&mut self) -> Result<char, JsoncError> {
        let line = self.line;
        let column = self.column;
        self.bump_char();
        let Some(escaped) = self.peek_char() else {
            return Err(self.error(JsoncErrorKind::UnexpectedEnd));
        };
        let simple = match escaped {
            '"' | '\\' | '/' => Some(escaped),
            'b' => Some('\u{0008}'),
            'f' => Some('\u{000c}'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            _ => None,
        };
        if let Some(character) = simple {
            self.bump_char();
            return Ok(character);
        }
        if escaped == 'u' {
            self.bump_char();
            return self.parse_unicode_escape(line, column);
        }
        Err(JsoncError {
            kind: JsoncErrorKind::InvalidString,
            line,
            column,
        })
    }

    /// Combines valid surrogate pairs and rejects lone surrogates at their escape location.
    fn parse_unicode_escape(&mut self, line: usize, column: usize) -> Result<char, JsoncError> {
        let first = self.parse_hex_quad(line, column)?;
        let scalar = if (0xd800..=0xdbff).contains(&first) {
            if self.peek() != Some(b'\\') {
                return Err(JsoncError {
                    kind: JsoncErrorKind::InvalidUnicodeEscape,
                    line,
                    column,
                });
            }
            self.bump_ascii();
            if self.peek() != Some(b'u') {
                return Err(self.error(JsoncErrorKind::InvalidUnicodeEscape));
            }
            self.bump_ascii();
            let second = self.parse_hex_quad(line, column)?;
            if !(0xdc00..=0xdfff).contains(&second) {
                return Err(JsoncError {
                    kind: JsoncErrorKind::InvalidUnicodeEscape,
                    line,
                    column,
                });
            }
            0x10000 + ((u32::from(first) - 0xd800) << 10) + (u32::from(second) - 0xdc00)
        } else if (0xdc00..=0xdfff).contains(&first) {
            return Err(JsoncError {
                kind: JsoncErrorKind::InvalidUnicodeEscape,
                line,
                column,
            });
        } else {
            u32::from(first)
        };
        char::from_u32(scalar).ok_or(JsoncError {
            kind: JsoncErrorKind::InvalidUnicodeEscape,
            line,
            column,
        })
    }

    /// Reads exactly four hexadecimal digits without changing Unicode column semantics.
    fn parse_hex_quad(&mut self, line: usize, column: usize) -> Result<u16, JsoncError> {
        let mut value = 0_u16;
        for _ in 0..4 {
            let Some(byte) = self.peek() else {
                return Err(JsoncError {
                    kind: JsoncErrorKind::InvalidUnicodeEscape,
                    line,
                    column,
                });
            };
            let digit = match byte {
                b'0'..=b'9' => u16::from(byte - b'0'),
                b'a'..=b'f' => u16::from(byte - b'a' + 10),
                b'A'..=b'F' => u16::from(byte - b'A' + 10),
                _ => {
                    return Err(JsoncError {
                        kind: JsoncErrorKind::InvalidUnicodeEscape,
                        line: self.line,
                        column: self.column,
                    });
                }
            };
            value = (value << 4) | digit;
            self.bump_ascii();
        }
        Ok(value)
    }

    /// Enforces the JSON number grammar instead of relying on permissive float parsing.
    fn parse_number(&mut self) -> Result<String, JsoncError> {
        let start = self.offset;
        if self.peek() == Some(b'-') {
            self.bump_ascii();
        }
        match self.peek() {
            Some(b'0') => {
                self.bump_ascii();
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.error(JsoncErrorKind::InvalidNumber));
                }
            }
            Some(b'1'..=b'9') => {
                self.bump_ascii();
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.bump_ascii();
                }
            }
            _ => return Err(self.error(JsoncErrorKind::InvalidNumber)),
        }
        if self.peek() == Some(b'.') {
            self.bump_ascii();
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error(JsoncErrorKind::InvalidNumber));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.bump_ascii();
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.bump_ascii();
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.bump_ascii();
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error(JsoncErrorKind::InvalidNumber));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.bump_ascii();
            }
        }
        Ok(self.source[start..self.offset].to_owned())
    }

    /// Consumes a literal byte-for-byte so partial keywords fail at the first mismatch.
    fn consume_literal(&mut self, literal: &str) -> Result<(), JsoncError> {
        for expected in literal.bytes() {
            if self.peek() != Some(expected) {
                return Err(self.error(JsoncErrorKind::UnexpectedToken));
            }
            self.bump_ascii();
        }
        Ok(())
    }

    /// Consumes one expected delimiter and distinguishes missing input from wrong input.
    fn consume_ascii(&mut self, expected: u8) -> Result<(), JsoncError> {
        if self.peek() != Some(expected) {
            let kind = if self.peek().is_none() {
                JsoncErrorKind::UnexpectedEnd
            } else {
                JsoncErrorKind::UnexpectedToken
            };
            return Err(self.error(kind));
        }
        self.bump_ascii();
        Ok(())
    }

    /// Skips whitespace and JSONC comments while retaining exact CRLF-aware coordinates.
    fn skip_trivia(&mut self) -> Result<(), JsoncError> {
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                self.bump_ascii();
            }
            if self.peek() != Some(b'/') {
                return Ok(());
            }
            let start_line = self.line;
            let start_column = self.column;
            self.bump_ascii();
            match self.peek() {
                Some(b'/') => {
                    self.bump_ascii();
                    while !matches!(self.peek(), None | Some(b'\r' | b'\n')) {
                        self.bump_char();
                    }
                }
                Some(b'*') => {
                    self.bump_ascii();
                    let mut closed = false;
                    while self.peek().is_some() {
                        if self.peek() == Some(b'*') && self.peek_next() == Some(b'/') {
                            self.bump_ascii();
                            self.bump_ascii();
                            closed = true;
                            break;
                        }
                        self.bump_char();
                    }
                    if !closed {
                        return Err(JsoncError {
                            kind: JsoncErrorKind::UnterminatedComment,
                            line: start_line,
                            column: start_column,
                        });
                    }
                }
                _ => {
                    return Err(JsoncError {
                        kind: JsoncErrorKind::UnexpectedToken,
                        line: start_line,
                        column: start_column,
                    });
                }
            }
        }
    }

    /// Builds a syntax error at the current cursor without losing its one-based location.
    fn error(&self, kind: JsoncErrorKind) -> JsoncError {
        JsoncError {
            kind,
            line: self.line,
            column: self.column,
        }
    }

    /// Returns the next source byte for ASCII grammar decisions.
    fn peek(&self) -> Option<u8> {
        self.source.as_bytes().get(self.offset).copied()
    }

    /// Looks one byte ahead for two-byte comment delimiters.
    fn peek_next(&self) -> Option<u8> {
        self.source
            .as_bytes()
            .get(self.offset.saturating_add(1))
            .copied()
    }

    /// Returns the next complete Unicode scalar at the maintained UTF-8 boundary.
    fn peek_char(&self) -> Option<char> {
        self.source.get(self.offset..)?.chars().next()
    }

    /// Advances ASCII syntax by one byte and updates CRLF-aware line and column state.
    fn bump_ascii(&mut self) {
        if let Some(byte) = self.peek() {
            self.offset += 1;
            self.advance_position(char::from(byte));
        }
    }

    /// Advances raw string and comment content by one full UTF-8 scalar.
    fn bump_char(&mut self) {
        if let Some(character) = self.peek_char() {
            self.offset += character.len_utf8();
            self.advance_position(character);
        }
    }

    /// Counts columns by Unicode scalars and treats CRLF as one line break.
    fn advance_position(&mut self, character: char) {
        match character {
            '\r' => {
                self.line = self.line.saturating_add(1);
                self.column = 1;
                self.previous_was_cr = true;
            }
            '\n' if self.previous_was_cr => {
                self.column = 1;
                self.previous_was_cr = false;
            }
            '\n' => {
                self.line = self.line.saturating_add(1);
                self.column = 1;
                self.previous_was_cr = false;
            }
            _ => {
                self.column = self.column.saturating_add(1);
                self.previous_was_cr = false;
            }
        }
    }
}
