// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded byte-stream and in-process channel transports for JSON-RPC messages.

use std::io::Write;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, to_writer};

use crate::error::{FrameError, LspError};
use crate::framing::{MAX_BODY_BYTES, read_frame, write_frame};
use crate::protocol::JsonRpcMessage;

mod channel;
mod stdio;

pub use channel::{ChannelPeer, ChannelTransport};
pub use stdio::{StdioTransport, build_lsp_command, build_windows_cmd_line};

/// Message transport used by the asynchronous session dispatcher.
pub trait LspTransport: Send + Sync + std::fmt::Debug {
    /// Queues one JSON-RPC message without waiting for a server response.
    fn send(&self, message: &JsonRpcMessage) -> Result<(), LspError>;
    /// Returns a message, a receive timeout, or a structured transport failure.
    fn receive(&self, timeout: Duration) -> Result<Option<JsonRpcMessage>, LspError>;
    /// Interrupts a concurrent blocking `receive` so the dispatcher can re-check deadlines,
    /// cancellation, or a replaced transport. Default implementations may be no-ops.
    fn wake(&self) {}
    /// Stops transport workers and releases any child-process resources.
    fn shutdown(&self);
}

/// Encodes a typed message with a writer that refuses bytes beyond the body cap.
fn encode_frame(message: &JsonRpcMessage) -> Result<Vec<u8>, LspError> {
    let value = message.to_value()?;
    let mut body = CappedVec::new(MAX_BODY_BYTES);
    let serialized = to_writer(&mut body, &value);
    if body.exceeded {
        return Err(FrameError::BodyTooLarge.into());
    }
    serialized.map_err(|error| LspError::Json(error.to_string()))?;
    let mut frame = Vec::with_capacity(body.bytes.len().saturating_add(32));
    write_frame(&mut frame, &body.bytes)?;
    Ok(frame)
}

/// Decodes one framed stream into exactly one validated JSON-RPC envelope.
fn decode_frame(frame: &[u8]) -> Result<JsonRpcMessage, LspError> {
    let mut reader = frame;
    let body = read_frame(&mut reader)?.ok_or(LspError::Disconnected)?;
    if !reader.is_empty() {
        return Err(LspError::Protocol(
            "channel frame contains trailing bytes".into(),
        ));
    }
    decode_body(&body)
}

/// Decodes one prebounded JSON body into a validated JSON-RPC envelope.
fn decode_body(body: &[u8]) -> Result<JsonRpcMessage, LspError> {
    if body.len() > MAX_BODY_BYTES {
        return Err(FrameError::BodyTooLarge.into());
    }
    let value: Value =
        serde_json::from_slice(body).map_err(|error| LspError::Json(error.to_string()))?;
    JsonRpcMessage::from_value(value)
}

/// Writes one JSON message body while preventing an over-limit temporary allocation.
struct CappedVec {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl CappedVec {
    /// Starts with a small capacity and a hard serialized-body ceiling.
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(512),
            limit,
            exceeded: false,
        }
    }
}

impl Write for CappedVec {
    /// Appends a complete serialization chunk only if it remains under the byte cap.
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let end = self.bytes.len().checked_add(bytes.len()).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "JSON body size overflow")
        })?;
        if end > self.limit {
            self.exceeded = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "JSON body exceeds LSP message limit",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// Reports successful completion for the `serde_json` streaming writer.
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Recovers poisoned synchronization state without panicking in transport teardown.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
