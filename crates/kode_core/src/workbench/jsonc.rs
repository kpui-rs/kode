// @author kongweiguang
#![deny(unsafe_code)]

//! Strict dependency-free JSONC parsing with bounded input and precise source locations.

use std::collections::BTreeMap;
use std::fmt;

mod edit;
mod parser;

pub use edit::update_jsonc_setting;

/// Maximum UTF-8 source accepted by the parser.
pub const MAX_JSONC_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of nested JSON arrays and objects.
pub const MAX_JSONC_DEPTH: usize = 64;

/// A parsed JSON value with the source location of its value token.
#[derive(Clone, Debug, PartialEq)]
pub struct JsonValue {
    pub(super) kind: JsonValueKind,
    pub(super) line: usize,
    pub(super) column: usize,
}

/// JSON value variants accepted by the strict JSONC grammar.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum JsonValueKind {
    /// The JSON `null` literal.
    Null,
    /// A JSON boolean.
    Bool(bool),
    /// A validated JSON number kept in source spelling.
    Number(String),
    /// A decoded UTF-8 string.
    String(String),
    /// An ordered sequence of values.
    Array(Vec<JsonValue>),
    /// An object with unique property names in key order.
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    /// Returns the parsed value variant.
    #[must_use]
    pub const fn kind(&self) -> &JsonValueKind {
        &self.kind
    }

    /// Returns the one-based source line of the value token.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Returns the one-based Unicode scalar column of the value token.
    #[must_use]
    pub const fn column(&self) -> usize {
        self.column
    }

    /// Returns an object map when the value is an object.
    #[must_use]
    pub fn as_object(&self) -> Option<&BTreeMap<String, Self>> {
        match &self.kind {
            JsonValueKind::Object(value) => Some(value),
            _ => None,
        }
    }

    /// Returns an array slice when the value is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Self]> {
        match &self.kind {
            JsonValueKind::Array(value) => Some(value),
            _ => None,
        }
    }

    /// Looks up one object property.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_object().and_then(|object| object.get(key))
    }

    /// Returns a string slice when the value is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match &self.kind {
            JsonValueKind::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns a boolean when the value is a boolean.
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        match &self.kind {
            JsonValueKind::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Parses a signed integer without accepting fractional or exponent forms.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match &self.kind {
            JsonValueKind::Number(value) => value.parse().ok(),
            _ => None,
        }
    }

    /// Parses a non-negative integer without accepting fractional or exponent forms.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match &self.kind {
            JsonValueKind::Number(value) => value.parse().ok(),
            _ => None,
        }
    }

    /// Parses a finite floating-point number.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match &self.kind {
            JsonValueKind::Number(value) => {
                value.parse().ok().filter(|number: &f64| number.is_finite())
            }
            _ => None,
        }
    }
}

/// Structured syntax failures with exact one-based source coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JsoncErrorKind {
    /// The source exceeds the configured byte limit.
    InputTooLarge,
    /// The source ended while a value or delimiter was required.
    UnexpectedEnd,
    /// A token is not valid at the current grammar position.
    UnexpectedToken,
    /// A string contains an invalid escape or unescaped control character.
    InvalidString,
    /// A Unicode escape contains invalid hex or an unpaired surrogate.
    InvalidUnicodeEscape,
    /// A number does not match the JSON number grammar.
    InvalidNumber,
    /// An object property name is repeated.
    DuplicateObjectKey,
    /// A block comment is not terminated.
    UnterminatedComment,
    /// The input contains more than the supported container nesting depth.
    DepthLimitExceeded,
    /// Non-trivia bytes follow the root value.
    TrailingCharacters,
}

/// A JSONC syntax error and its one-based source location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsoncError {
    pub(super) kind: JsoncErrorKind,
    pub(super) line: usize,
    pub(super) column: usize,
}

impl JsoncError {
    /// Returns the stable error category.
    #[must_use]
    pub const fn kind(self) -> JsoncErrorKind {
        self.kind
    }

    /// Returns the one-based source line.
    #[must_use]
    pub const fn line(self) -> usize {
        self.line
    }

    /// Returns the one-based Unicode scalar column.
    #[must_use]
    pub const fn column(self) -> usize {
        self.column
    }
}

impl fmt::Display for JsoncError {
    /// Reports only the stable category and source coordinates.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:?} at {}:{}",
            self.kind, self.line, self.column
        )
    }
}

impl std::error::Error for JsoncError {}

/// A stateless parser for strict JSON with line comments, block comments, and trailing commas.
#[derive(Clone, Copy, Debug, Default)]
pub struct JsoncParser;

impl JsoncParser {
    /// Parses one UTF-8 JSONC document, rejecting oversized or over-nested input.
    pub fn parse(&self, source: &str) -> Result<JsonValue, JsoncError> {
        parser::parse(source)
    }
}

#[cfg(test)]
#[path = "jsonc/tests.rs"]
mod tests;
