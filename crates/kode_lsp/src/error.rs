// @author kongweiguang
#![deny(unsafe_code)]

//! Structured failures exposed by the LSP transport boundary.

use std::io;

use crate::position::PositionError;
use crate::sync::SyncIneligibilityReason;

/// Failure reported by transport, framing, protocol, request, or position handling.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LspError {
    /// An operating-system or pipe operation failed.
    Io {
        /// The standard library error category.
        kind: io::ErrorKind,
        /// A stable human-readable detail string.
        message: String,
    },
    /// A framed message violated the LSP framing contract.
    Frame(FrameError),
    /// A message body was not valid JSON.
    Json(String),
    /// A JSON value did not match the JSON-RPC 2.0 envelope.
    Protocol(String),
    /// The peer closed its stream or exited before a complete response arrived.
    Disconnected,
    /// A request reached its local deadline.
    Timeout,
    /// A request was cancelled locally or by its cancellation token.
    Cancelled,
    /// A response did not match the currently published analysis identity.
    StaleResponseDropped,
    /// A source coordinate was outside the selected encoding's scalar boundaries.
    Position(PositionError),
    /// The server returned a JSON-RPC error for a feature request.
    ServerResponse {
        /// The server-defined numeric error code.
        code: i64,
        /// The server's explanation.
        message: String,
        /// Optional server-provided error details.
        data: Option<serde_json::Value>,
    },
    /// A required source snapshot for converting a server range is unavailable.
    MissingDocumentText(String),
    /// A workspace edit contains ranges that overlap in one document.
    OverlappingEdits(String),
    /// An external formatter cannot run until the workspace is trusted.
    WorkspaceTrustRequired,
    /// The requested document is not eligible for full-text synchronization.
    SyncIneligible(SyncIneligibilityReason),
    /// The monotonically increasing request identifier space was exhausted.
    RequestIdExhausted,
    /// The current server generation or position encoding does not match the stamp.
    StampMismatch,
    /// The server selected a position encoding this client does not implement.
    UnsupportedPositionEncoding(String),
    /// A bounded outbound queue is full.
    TransportBusy,
}

impl LspError {
    /// Converts an I/O failure without retaining a non-cloneable `io::Error` value.
    #[must_use]
    pub fn from_io(error: io::Error) -> Self {
        Self::Io {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

/// Exact failure categories for Content-Length framed messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameError {
    /// The header exceeded its fixed 8 KiB maximum before its terminator arrived.
    HeaderTooLarge,
    /// The body length exceeded the fixed 16 MiB maximum.
    BodyTooLarge,
    /// The header did not contain a valid field separator or field name.
    MalformedHeader,
    /// The header contained more than one Content-Length field.
    DuplicateContentLength,
    /// The required Content-Length field was absent.
    MissingContentLength,
    /// Content-Length was empty, non-decimal, or outside the supported integer range.
    InvalidContentLength,
    /// The stream ended after a partial header or body.
    TruncatedFrame,
}

impl From<FrameError> for LspError {
    /// Preserves framing errors as a structured top-level failure.
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

impl From<PositionError> for LspError {
    /// Preserves exact coordinate failure information across the public error boundary.
    fn from(error: PositionError) -> Self {
        Self::Position(error)
    }
}
