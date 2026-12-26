// @author kongweiguang
#![deny(unsafe_code)]

//! Lightweight JSON-RPC sender for transports without session-level response tracking.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use serde_json::Value;

use kode_core::services::RequestId;

use crate::error::LspError;
use crate::protocol::JsonRpcMessage;
use crate::transport::LspTransport;

/// Shared sender that allocates explicit monotonically increasing JSON-RPC IDs.
#[derive(Clone)]
pub struct JsonRpcClient {
    transport: Arc<RwLock<Arc<dyn LspTransport>>>,
    next_id: Arc<AtomicU64>,
}

impl std::fmt::Debug for JsonRpcClient {
    /// Avoids exposing transport internals while identifying the sender type.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JsonRpcClient")
            .finish_non_exhaustive()
    }
}

impl JsonRpcClient {
    /// Creates a sender over one shared transport.
    #[must_use]
    pub fn new(transport: Arc<dyn LspTransport>) -> Self {
        Self {
            transport: Arc::new(RwLock::new(transport)),
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    /// Allocates an ID, sends a request, and returns its explicit tracking identity.
    pub fn request(
        &self,
        method: impl Into<String>,
        params: Option<Value>,
    ) -> Result<RequestId, LspError> {
        let id = self.allocate_id()?;
        self.send_request_with_id(id, method, params)?;
        Ok(id)
    }

    /// Sends a notification without allocating an ID.
    pub fn notify(&self, method: impl Into<String>, params: Option<Value>) -> Result<(), LspError> {
        self.transport()
            .send(&JsonRpcMessage::notification(method, params))
    }

    /// Allocates an ID before session code installs its pending response slot.
    pub(crate) fn allocate_id(&self) -> Result<RequestId, LspError> {
        self.next_id
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_add(1)
            })
            .map(|value| RequestId::new(u128::from(value)))
            .map_err(|_| LspError::RequestIdExhausted)
    }

    /// Sends a request after the caller has installed response tracking.
    pub(crate) fn send_request_with_id(
        &self,
        id: RequestId,
        method: impl Into<String>,
        params: Option<Value>,
    ) -> Result<(), LspError> {
        self.transport()
            .send(&JsonRpcMessage::request(id, method, params)?)
    }

    /// Sends a notification through the same transport used by this sender.
    pub(crate) fn send_notification(
        &self,
        method: impl Into<String>,
        params: Option<Value>,
    ) -> Result<(), LspError> {
        self.notify(method, params)
    }

    /// Sends a JSON-RPC response to a server-originated request.
    pub(crate) fn send_response(
        &self,
        id: crate::protocol::RpcId,
        result: Option<Value>,
        error: Option<crate::protocol::JsonRpcError>,
    ) -> Result<(), LspError> {
        self.transport().send(&JsonRpcMessage::Response(
            crate::protocol::JsonRpcResponse { id, result, error },
        ))
    }

    /// Exposes the transport for a receiver loop owned by `LspSession`.
    pub(crate) fn transport(&self) -> Arc<dyn LspTransport> {
        Arc::clone(&read_recover(&self.transport))
    }

    /// Swaps the transport while preserving the request identifier sequence.
    pub(crate) fn replace_transport(&self, transport: Arc<dyn LspTransport>) {
        *write_recover(&self.transport) = transport;
    }
}

/// Reads through a poisoned lock while preserving the last installed transport.
fn read_recover<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Writes through a poisoned lock while preserving request dispatch availability.
fn write_recover<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
