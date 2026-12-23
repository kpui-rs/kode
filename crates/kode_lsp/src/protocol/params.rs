// @author kongweiguang
#![deny(unsafe_code)]

//! Typed LSP method parameter adapters built from JSON values.

use serde_json::{Map, Number, Value};

use kode_core::services::RequestId;

use crate::error::LspError;
use crate::protocol::RpcId;
/// Parameters for `$/cancelRequest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CancelRequestParams {
    /// The locally allocated request identity to cancel.
    pub id: RequestId,
}

impl CancelRequestParams {
    /// Encodes the cancellation ID using the JSON-RPC numeric representation.
    pub fn to_value(self) -> Result<Value, LspError> {
        let id = RpcId::from_request_id(self.id)?;
        Ok(single_field("id", id.to_value()))
    }

    /// Parses cancellation parameters and rejects non-numeric identifiers.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        let raw = object_field(value, "id")?
            .as_u64()
            .ok_or_else(|| LspError::Protocol("cancel request id must be unsigned".into()))?;
        Ok(Self {
            id: RequestId::new(u128::from(raw)),
        })
    }
}

/// Parameters for `textDocument/didOpen`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DidOpenParams {
    /// Document URI understood by the language server.
    pub uri: String,
    /// Language identifier selected by the host.
    pub language_id: String,
    /// Monotonic LSP document version.
    pub version: u64,
    /// Complete UTF-8 document text.
    pub text: String,
}

impl DidOpenParams {
    /// Encodes a complete document open notification without serde derives.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut document = Map::new();
        document.insert("uri".into(), Value::String(self.uri.clone()));
        document.insert("languageId".into(), Value::String(self.language_id.clone()));
        document.insert("version".into(), Value::Number(Number::from(self.version)));
        document.insert("text".into(), Value::String(self.text.clone()));
        single_field("textDocument", Value::Object(document))
    }

    /// Parses the strongly typed document identity and text fields.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        let document = object_field(value, "textDocument")?;
        Ok(Self {
            uri: string_field(document, "uri")?.to_owned(),
            language_id: string_field(document, "languageId")?.to_owned(),
            version: unsigned_field(document, "version")?,
            text: string_field(document, "text")?.to_owned(),
        })
    }
}

/// Parameters for a full-text `textDocument/didChange` notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DidChangeParams {
    /// Document URI understood by the language server.
    pub uri: String,
    /// Monotonic LSP document version.
    pub version: u64,
    /// Replacement text for the full document.
    pub text: String,
}

impl DidChangeParams {
    /// Encodes a full-text change event.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut identifier = Map::new();
        identifier.insert("uri".into(), Value::String(self.uri.clone()));
        identifier.insert("version".into(), Value::Number(Number::from(self.version)));
        let mut change = Map::new();
        change.insert("text".into(), Value::String(self.text.clone()));
        let mut params = Map::new();
        params.insert("textDocument".into(), Value::Object(identifier));
        params.insert(
            "contentChanges".into(),
            Value::Array(vec![Value::Object(change)]),
        );
        Value::Object(params)
    }

    /// Parses the one full-text content change emitted by this client.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        let document = object_field(value, "textDocument")?;
        let changes = value
            .get("contentChanges")
            .and_then(Value::as_array)
            .ok_or_else(|| LspError::Protocol("contentChanges must be an array".into()))?;
        if changes.len() != 1 {
            return Err(LspError::Protocol(
                "full sync requires exactly one content change".into(),
            ));
        }
        Ok(Self {
            uri: string_field(document, "uri")?.to_owned(),
            version: unsigned_field(document, "version")?,
            text: string_field(&changes[0], "text")?.to_owned(),
        })
    }
}

/// Parameters for `textDocument/publishDiagnostics`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticsParams {
    /// Document URI reported by the server.
    pub uri: String,
    /// Optional server document version.
    pub version: Option<u64>,
    /// Opaque diagnostic objects preserved for downstream decoding.
    pub diagnostics: Vec<Value>,
}

impl DiagnosticsParams {
    /// Parses a diagnostics notification while preserving forward-compatible diagnostic data.
    pub fn from_value(value: &Value) -> Result<Self, LspError> {
        let document = value
            .as_object()
            .ok_or_else(|| LspError::Protocol("diagnostics params must be an object".into()))?;
        let version = match document.get("version") {
            Some(value) => Some(value.as_u64().ok_or_else(|| {
                LspError::Protocol("diagnostics version must be unsigned".into())
            })?),
            None => None,
        };
        let diagnostics = document
            .get("diagnostics")
            .and_then(Value::as_array)
            .ok_or_else(|| LspError::Protocol("diagnostics must be an array".into()))?
            .clone();
        Ok(Self {
            uri: string_field(value, "uri")?.to_owned(),
            version,
            diagnostics,
        })
    }
}

/// Creates a one-property object for compact parameter builders.
fn single_field(name: &str, value: Value) -> Value {
    let mut object = Map::new();
    object.insert(name.into(), value);
    Value::Object(object)
}

/// Returns an object property after validating its parent object.
fn object_field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, LspError> {
    value
        .as_object()
        .and_then(|object| object.get(name))
        .ok_or_else(|| LspError::Protocol(format!("{name} must be present")))
}

/// Returns a required string property.
fn string_field<'a>(value: &'a Value, name: &str) -> Result<&'a str, LspError> {
    object_field(value, name)?
        .as_str()
        .ok_or_else(|| LspError::Protocol(format!("{name} must be a string")))
}

/// Returns a required unsigned integer property.
fn unsigned_field(value: &Value, name: &str) -> Result<u64, LspError> {
    object_field(value, name)?
        .as_u64()
        .ok_or_else(|| LspError::Protocol(format!("{name} must be unsigned")))
}
