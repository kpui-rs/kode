// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded in-process duplex channel transport for fake and embedded LSP peers.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::time::Duration;

use crate::error::{FrameError, LspError};
use crate::framing::{MAX_BODY_BYTES, write_frame};
use crate::protocol::JsonRpcMessage;

use super::{LspTransport, decode_frame, encode_frame, lock_recover};
/// In-process duplex transport whose server side can inject frames or close either direction.
pub struct ChannelTransport {
    outbound: SyncSender<Vec<u8>>,
    incoming: Mutex<Receiver<Result<Vec<u8>, LspError>>>,
    closed: AtomicBool,
}

impl std::fmt::Debug for ChannelTransport {
    /// Reports only whether the local endpoint has been closed.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChannelTransport")
            .field("closed", &self.closed.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

/// Test or embedded-server endpoint paired with a `ChannelTransport`.
pub struct ChannelPeer {
    outbound: Option<SyncSender<Result<Vec<u8>, LspError>>>,
    incoming: Receiver<Vec<u8>>,
}

impl std::fmt::Debug for ChannelPeer {
    /// Avoids exposing message queues in debug output.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChannelPeer")
            .finish_non_exhaustive()
    }
}

impl ChannelTransport {
    /// Creates two bounded directions with capacity 4 frames each.
    #[must_use]
    pub fn pair() -> (Self, ChannelPeer) {
        let (to_peer_tx, to_peer_rx) = mpsc::sync_channel(4);
        let (to_client_tx, to_client_rx) = mpsc::sync_channel(4);
        (
            Self {
                outbound: to_peer_tx,
                incoming: Mutex::new(to_client_rx),
                closed: AtomicBool::new(false),
            },
            ChannelPeer {
                outbound: Some(to_client_tx),
                incoming: to_peer_rx,
            },
        )
    }
}

impl LspTransport for ChannelTransport {
    /// Encodes and sends one frame without blocking on an in-process peer.
    fn send(&self, message: &JsonRpcMessage) -> Result<(), LspError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(LspError::Disconnected);
        }
        match self.outbound.try_send(encode_frame(message)?) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(LspError::TransportBusy),
            Err(TrySendError::Disconnected(_)) => Err(LspError::Disconnected),
        }
    }

    /// Receives and validates a message with a caller-selected upper wait bound.
    fn receive(&self, timeout: Duration) -> Result<Option<JsonRpcMessage>, LspError> {
        let receiver = lock_recover(&self.incoming);
        match receiver.recv_timeout(timeout) {
            Ok(Ok(frame)) => decode_frame(&frame).map(Some),
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(LspError::Disconnected),
        }
    }

    /// Disconnects the client endpoint and releases its queue.
    fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
    }
}

impl ChannelPeer {
    /// Receives one client frame and decodes its JSON-RPC envelope.
    pub fn receive(&self, timeout: Duration) -> Result<Option<JsonRpcMessage>, LspError> {
        match self.incoming.recv_timeout(timeout) {
            Ok(frame) => decode_frame(&frame).map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(LspError::Disconnected),
        }
    }

    /// Sends one server message into the client receive direction.
    pub fn send(&self, message: &JsonRpcMessage) -> Result<(), LspError> {
        let sender = self.outbound.as_ref().ok_or(LspError::Disconnected)?;
        match sender.try_send(Ok(encode_frame(message)?)) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(LspError::TransportBusy),
            Err(TrySendError::Disconnected(_)) => Err(LspError::Disconnected),
        }
    }

    /// Injects one raw JSON body to test malformed or unknown peer payloads.
    pub fn send_raw_body(&self, body: Vec<u8>) -> Result<(), LspError> {
        if body.len() > MAX_BODY_BYTES {
            return Err(FrameError::BodyTooLarge.into());
        }
        let sender = self.outbound.as_ref().ok_or(LspError::Disconnected)?;
        let mut frame = Vec::with_capacity(body.len().saturating_add(32));
        write_frame(&mut frame, &body)?;
        sender
            .try_send(Ok(frame))
            .map_err(|_| LspError::TransportBusy)
    }

    /// Injects a deterministic server read failure for crash-recovery tests.
    pub fn fail(&self, error: LspError) -> Result<(), LspError> {
        let sender = self.outbound.as_ref().ok_or(LspError::Disconnected)?;
        sender
            .try_send(Err(error))
            .map_err(|_| LspError::Disconnected)
    }

    /// Closes the server-to-client direction to simulate EOF or process exit.
    pub fn close_server_output(&mut self) {
        self.outbound = None;
    }

    /// Sends a typed UTF-16 `initialize` response without exposing `serde_json` to callers.
    pub fn respond_initialize_utf16(&self, id: crate::protocol::RpcId) -> Result<(), LspError> {
        self.send(&JsonRpcMessage::Response(crate::protocol::JsonRpcResponse {
            id,
            result: Some(serde_json::json!({
                "capabilities": { "positionEncoding": "utf-16" }
            })),
            error: None,
        }))
    }

    /// Sends a typed JSON-RPC `null` success response without exposing `serde_json` to callers.
    pub fn respond_null(&self, id: crate::protocol::RpcId) -> Result<(), LspError> {
        self.send(&JsonRpcMessage::Response(crate::protocol::JsonRpcResponse {
            id,
            result: Some(serde_json::Value::Null),
            error: None,
        }))
    }
}
