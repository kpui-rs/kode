// @author kongweiguang
#![deny(unsafe_code)]

//! Strongly typed document lifecycle parameters for incremental synchronization.

use std::fmt;

use serde_json::{Map, Number, Value};

use crate::error::LspError;

/// One zero-based LSP position measured in the negotiated encoding.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LspPosition {
    /// Zero-based logical line.
    pub line: u64,
    /// Zero-based encoded column.
    pub character: u64,
}

/// One half-open range measured in the negotiated LSP encoding.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LspRange {
    /// Inclusive start position.
    pub start: LspPosition,
    /// Exclusive end position.
    pub end: LspPosition,
}

/// One sequential incremental text change sent in `contentChanges`.
pub struct TextDocumentContentChangeEvent {
    /// Optional replacement range; `None` denotes a complete replacement.
    pub range: Option<LspRange>,
    /// Optional encoded length of the replaced range.
    pub range_length: Option<u64>,
    /// Replacement text, or full document text when `range` is absent.
    pub text: String,
}

/// Parameters for a ranged `textDocument/didChange` notification.
pub struct DidChangeIncrementalParams {
    /// Document URI understood by the language server.
    pub uri: String,
    /// Monotonic LSP document version.
    pub version: u64,
    /// Ordered changes, each applied to the result of the preceding change.
    pub changes: Vec<TextDocumentContentChangeEvent>,
}

/// Parameters for `textDocument/didSave`.
pub struct DidSaveParams {
    /// Document URI understood by the language server.
    pub uri: String,
    /// Optional complete source text included by servers that request it.
    pub text: Option<String>,
}

/// Parameters for `textDocument/didClose`.
pub struct DidCloseParams {
    /// Document URI understood by the language server.
    pub uri: String,
}

impl LspPosition {
    /// Encodes one position into the LSP object form.
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("line".into(), Value::Number(Number::from(self.line)));
        object.insert(
            "character".into(),
            Value::Number(Number::from(self.character)),
        );
        Value::Object(object)
    }

    /// Parses an LSP position and rejects negative or missing coordinates.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        Ok(Self {
            line: unsigned(value, "line")?,
            character: unsigned(value, "character")?,
        })
    }
}

impl LspRange {
    /// Encodes a range with explicit start and end positions.
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("start".into(), self.start.to_value());
        object.insert("end".into(), self.end.to_value());
        Value::Object(object)
    }

    /// Parses both endpoints without assuming that they are ordered.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        Ok(Self {
            start: LspPosition::from_value(required(value, "start")?)?,
            end: LspPosition::from_value(required(value, "end")?)?,
        })
    }
}

impl TextDocumentContentChangeEvent {
    /// Encodes a ranged or full-text event without derive-based serialization.
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        if let Some(range) = &self.range {
            object.insert("range".into(), range.to_value());
        }
        if let Some(length) = self.range_length {
            object.insert("rangeLength".into(), Value::Number(Number::from(length)));
        }
        object.insert("text".into(), Value::String(self.text.clone()));
        Value::Object(object)
    }

    /// Parses an event and validates the optional range-length integer.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        let range = match value.get("range") {
            Some(range) => Some(LspRange::from_value(range)?),
            None => None,
        };
        let range_length = match value.get("rangeLength") {
            Some(length) => Some(
                length
                    .as_u64()
                    .ok_or_else(|| LspError::Protocol("rangeLength must be unsigned".into()))?,
            ),
            None => None,
        };
        let text = required(value, "text")?
            .as_str()
            .ok_or_else(|| LspError::Protocol("change text must be a string".into()))?
            .to_owned();
        Ok(Self {
            range,
            range_length,
            text,
        })
    }
}

impl DidChangeIncrementalParams {
    /// Encodes all changes in their specified sequential application order.
    pub fn to_value(&self) -> Value {
        let mut document = Map::new();
        document.insert("uri".into(), Value::String(self.uri.clone()));
        document.insert("version".into(), Value::Number(Number::from(self.version)));
        let mut params = Map::new();
        params.insert("textDocument".into(), Value::Object(document));
        params.insert(
            "contentChanges".into(),
            Value::Array(
                self.changes
                    .iter()
                    .map(TextDocumentContentChangeEvent::to_value)
                    .collect(),
            ),
        );
        Value::Object(params)
    }

    /// Parses a non-empty incremental change sequence.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        let document = required(value, "textDocument")?;
        let changes = required(value, "contentChanges")?
            .as_array()
            .ok_or_else(|| LspError::Protocol("contentChanges must be an array".into()))?;
        if changes.is_empty() {
            return Err(LspError::Protocol(
                "incremental sync requires at least one content change".into(),
            ));
        }
        let parsed = changes
            .iter()
            .map(TextDocumentContentChangeEvent::from_value)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            uri: string(document, "uri")?.to_owned(),
            version: unsigned(document, "version")?,
            changes: parsed,
        })
    }
}

impl DidSaveParams {
    /// Encodes the URI and optional full text at top-level `params.text` per LSP 3.17.
    pub fn to_value(&self) -> Value {
        let mut document = Map::new();
        document.insert("uri".into(), Value::String(self.uri.clone()));
        let mut params = Map::new();
        params.insert("textDocument".into(), Value::Object(document));
        if let Some(text) = &self.text {
            params.insert("text".into(), Value::String(text.clone()));
        }
        Value::Object(params)
    }

    /// Parses save parameters reading optional full text from top-level `params.text`.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        let document = required(value, "textDocument")?;
        let text = match value.get("text") {
            Some(value) => Some(
                value
                    .as_str()
                    .ok_or_else(|| LspError::Protocol("saved text must be a string".into()))?
                    .to_owned(),
            ),
            None => None,
        };
        Ok(Self {
            uri: string(document, "uri")?.to_owned(),
            text,
        })
    }
}

impl DidCloseParams {
    /// Encodes the closed document identifier.
    pub fn to_value(&self) -> Value {
        let mut document = Map::new();
        document.insert("uri".into(), Value::String(self.uri.clone()));
        let mut params = Map::new();
        params.insert("textDocument".into(), Value::Object(document));
        Value::Object(params)
    }

    /// Parses a closed document identifier.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        Ok(Self {
            uri: string(required(value, "textDocument")?, "uri")?.to_owned(),
        })
    }
}

/// Formats one negotiated line and column pair.
impl fmt::Debug for LspPosition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LspPosition")
            .field("line", &self.line)
            .field("character", &self.character)
            .finish()
    }
}

/// Formats a half-open wire range.
impl fmt::Debug for LspRange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LspRange")
            .field("start", &self.start)
            .field("end", &self.end)
            .finish()
    }
}

/// Formats an incremental event without exposing source text.
impl fmt::Debug for TextDocumentContentChangeEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TextDocumentContentChangeEvent")
            .field("range", &self.range)
            .field("range_length", &self.range_length)
            .field("text_bytes", &self.text.len())
            .finish()
    }
}

/// Formats a document change by URI, version, and event count.
impl fmt::Debug for DidChangeIncrementalParams {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DidChangeIncrementalParams")
            .field("uri", &self.uri)
            .field("version", &self.version)
            .field("change_count", &self.changes.len())
            .finish()
    }
}

/// Formats save metadata without printing an optional full source body.
impl fmt::Debug for DidSaveParams {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DidSaveParams")
            .field("uri", &self.uri)
            .field("text_bytes", &self.text.as_ref().map(String::len))
            .finish()
    }
}

/// Formats the closed URI.
impl fmt::Debug for DidCloseParams {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DidCloseParams")
            .field("uri", &self.uri)
            .finish()
    }
}

/// Returns a required property after validating its containing JSON object.
fn required<'a>(value: &'a Value, name: &str) -> Result<&'a Value, LspError> {
    value
        .as_object()
        .and_then(|object| object.get(name))
        .ok_or_else(|| LspError::Protocol(format!("{name} must be present")))
}

/// Returns a required string property from one validated object.
fn string<'a>(value: &'a Value, name: &str) -> Result<&'a str, LspError> {
    required(value, name)?
        .as_str()
        .ok_or_else(|| LspError::Protocol(format!("{name} must be a string")))
}

/// Returns a required non-negative integer property from one validated object.
fn unsigned(value: &Value, name: &str) -> Result<u64, LspError> {
    required(value, name)?
        .as_u64()
        .ok_or_else(|| LspError::Protocol(format!("{name} must be unsigned")))
}
