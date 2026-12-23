// @author kongweiguang
#![deny(unsafe_code)]

//! Strongly typed JSON-RPC 2.0 envelopes with `serde_json::Value` boundary parsing.

use serde_json::{Map, Number, Value};

use kode_core::services::{DocumentId, RequestId};

use crate::error::LspError;

mod lifecycle;
mod params;

pub use lifecycle::{
    DidChangeIncrementalParams, DidCloseParams, DidSaveParams, LspPosition, LspRange,
    TextDocumentContentChangeEvent,
};
pub use params::{CancelRequestParams, DiagnosticsParams, DidChangeParams, DidOpenParams};

/// JSON-RPC identifier accepted on the wire.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RpcId {
    /// A non-negative integer identifier.
    Number(u64),
    /// A string identifier, accepted for server-originated messages.
    String(String),
}

impl RpcId {
    /// Converts the host's monotonic request identity to a wire number.
    pub fn from_request_id(id: RequestId) -> Result<Self, LspError> {
        u64::try_from(id.raw())
            .map(Self::Number)
            .map_err(|_| LspError::RequestIdExhausted)
    }

    /// Returns the host request identity for numeric wire IDs.
    #[must_use]
    pub fn request_id(&self) -> Option<RequestId> {
        match self {
            Self::Number(value) => Some(RequestId::new(u128::from(*value))),
            Self::String(_) => None,
        }
    }

    /// Converts this identifier to its JSON representation.
    fn to_value(&self) -> Value {
        match self {
            Self::Number(value) => Value::Number(Number::from(*value)),
            Self::String(value) => Value::String(value.clone()),
        }
    }

    /// Parses the non-null string or unsigned integer identifier forms.
    fn from_value(value: &Value) -> Result<Self, LspError> {
        match value {
            Value::String(value) => Ok(Self::String(value.clone())),
            Value::Number(value) => value
                .as_u64()
                .map(Self::Number)
                .ok_or_else(|| LspError::Protocol("request id must be an unsigned integer".into())),
            _ => Err(LspError::Protocol(
                "request id must be a string or integer".into(),
            )),
        }
    }
}

/// One JSON-RPC request received or sent by the LSP client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonRpcRequest {
    /// The unique request identifier.
    pub id: RpcId,
    /// The case-sensitive LSP method name.
    pub method: String,
    /// Optional JSON-RPC parameters.
    pub params: Option<Value>,
}

/// One JSON-RPC notification received or sent by the LSP client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonRpcNotification {
    /// The case-sensitive LSP method name.
    pub method: String,
    /// Optional JSON-RPC parameters.
    pub params: Option<Value>,
}

/// A JSON-RPC error object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonRpcError {
    /// The server-defined numeric error code.
    pub code: i64,
    /// A concise explanation from the peer.
    pub message: String,
    /// Optional server-defined details.
    pub data: Option<Value>,
}

/// One JSON-RPC response with exactly one result or error payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonRpcResponse {
    /// The response identifier copied from its request.
    pub id: RpcId,
    /// A successful result, including explicit JSON null when returned.
    pub result: Option<Value>,
    /// A server-side failure object.
    pub error: Option<JsonRpcError>,
}

/// A fully validated JSON-RPC 2.0 message envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JsonRpcMessage {
    /// A method call with an identifier and response expected.
    Request(JsonRpcRequest),
    /// A method call that does not receive a response.
    Notification(JsonRpcNotification),
    /// A result or error paired with an earlier request identifier.
    Response(JsonRpcResponse),
}

impl JsonRpcMessage {
    /// Parses a JSON value into a validated JSON-RPC 2.0 message.
    pub fn from_value(value: Value) -> Result<Self, LspError> {
        let object = value
            .as_object()
            .ok_or_else(|| LspError::Protocol("JSON-RPC message must be an object".into()))?;
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(LspError::Protocol("jsonrpc must equal 2.0".into()));
        }
        if let Some(method) = object.get("method") {
            let method = method
                .as_str()
                .ok_or_else(|| LspError::Protocol("method must be a string".into()))?
                .to_owned();
            let params = object.get("params").cloned();
            return if let Some(id) = object.get("id") {
                Ok(Self::Request(JsonRpcRequest {
                    id: RpcId::from_value(id)?,
                    method,
                    params,
                }))
            } else {
                Ok(Self::Notification(JsonRpcNotification { method, params }))
            };
        }
        let id = object
            .get("id")
            .ok_or_else(|| LspError::Protocol("response id is missing".into()))?;
        let result = object.get("result").cloned();
        let error = object.get("error").map(parse_error).transpose()?;
        if result.is_some() == error.is_some() {
            return Err(LspError::Protocol(
                "response must contain exactly one of result or error".into(),
            ));
        }
        Ok(Self::Response(JsonRpcResponse {
            id: RpcId::from_value(id)?,
            result,
            error,
        }))
    }

    /// Builds a request envelope from a host request ID and method parameters.
    pub fn request(
        id: RequestId,
        method: impl Into<String>,
        params: Option<Value>,
    ) -> Result<Self, LspError> {
        Ok(Self::Request(JsonRpcRequest {
            id: RpcId::from_request_id(id)?,
            method: method.into(),
            params,
        }))
    }

    /// Builds a notification envelope, including notifications unknown to this client.
    #[must_use]
    pub fn notification(method: impl Into<String>, params: Option<Value>) -> Self {
        Self::Notification(JsonRpcNotification {
            method: method.into(),
            params,
        })
    }

    /// Encodes this typed message into its JSON object representation.
    pub fn to_value(&self) -> Result<Value, LspError> {
        let mut object = Map::new();
        object.insert("jsonrpc".into(), Value::String("2.0".into()));
        match self {
            Self::Request(request) => {
                object.insert("id".into(), request.id.to_value());
                object.insert("method".into(), Value::String(request.method.clone()));
                insert_params(&mut object, request.params.as_ref());
            }
            Self::Notification(notification) => {
                object.insert("method".into(), Value::String(notification.method.clone()));
                insert_params(&mut object, notification.params.as_ref());
            }
            Self::Response(response) => {
                if response.result.is_some() == response.error.is_some() {
                    return Err(LspError::Protocol(
                        "response must contain exactly one of result or error".into(),
                    ));
                }
                object.insert("id".into(), response.id.to_value());
                if let Some(result) = &response.result {
                    object.insert("result".into(), result.clone());
                }
                if let Some(error) = &response.error {
                    object.insert("error".into(), error_to_value(error));
                }
            }
        }
        Ok(Value::Object(object))
    }
}

/// Parses the required JSON-RPC error fields and optional data value.
fn parse_error(value: &Value) -> Result<JsonRpcError, LspError> {
    let code = value
        .get("code")
        .and_then(Value::as_i64)
        .ok_or_else(|| LspError::Protocol("error code must be an integer".into()))?;
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .ok_or_else(|| LspError::Protocol("error message must be a string".into()))?
        .to_owned();
    Ok(JsonRpcError {
        code,
        message,
        data: value.get("data").cloned(),
    })
}

/// Encodes a structured JSON-RPC error without derive-based serialization.
fn error_to_value(error: &JsonRpcError) -> Value {
    let mut object = Map::new();
    object.insert("code".into(), Value::Number(Number::from(error.code)));
    object.insert("message".into(), Value::String(error.message.clone()));
    if let Some(data) = &error.data {
        object.insert("data".into(), data.clone());
    }
    Value::Object(object)
}

/// Inserts optional request or notification parameters into an output object.
fn insert_params(object: &mut Map<String, Value>, params: Option<&Value>) {
    if let Some(params) = params {
        object.insert("params".into(), params.clone());
    }
}

/// Ensures initialize advertises all position encodings this client can convert losslessly.
pub(crate) fn advertise_position_encodings(mut params: Value) -> Result<Value, LspError> {
    let root = params
        .as_object_mut()
        .ok_or_else(|| LspError::Protocol("initialize params must be an object".into()))?;
    let capabilities = root
        .entry("capabilities")
        .or_insert_with(|| Value::Object(Map::new()));
    let capabilities = capabilities
        .as_object_mut()
        .ok_or_else(|| LspError::Protocol("initialize capabilities must be an object".into()))?;
    let general = capabilities
        .entry("general")
        .or_insert_with(|| Value::Object(Map::new()));
    let general = general
        .as_object_mut()
        .ok_or_else(|| LspError::Protocol("general capabilities must be an object".into()))?;
    if let Some(encodings) = general.get("positionEncodings") {
        if !encodings
            .as_array()
            .is_some_and(|values| values.iter().all(|value| value.as_str().is_some()))
        {
            return Err(LspError::Protocol(
                "general.positionEncodings must be an array of strings".into(),
            ));
        }
    } else {
        general.insert(
            "positionEncodings".into(),
            Value::Array(
                ["utf-8", "utf-16", "utf-32"]
                    .into_iter()
                    .map(|encoding| Value::String(encoding.into()))
                    .collect(),
            ),
        );
    }
    Ok(params)
}

/// Keeps the document identity type visible to downstream LSP service adapters.
pub type LspDocumentId = DocumentId;
