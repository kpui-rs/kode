// @author kongweiguang

//! Cancellable in-process duplex transport for extension RPC calls.

mod stdio;
mod supervisor;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kode_core::services::RequestId;

use super::error::PluginHostError;
use super::rpc::{PluginRpcRequest, PluginRpcResponse};

pub use stdio::StdioSubprocessTransport;

/// Starts a libtest child with stderr reserved for binary RPC frames.
#[cfg(test)]
pub(super) fn spawn_test_harness() -> Result<StdioSubprocessTransport, PluginHostError> {
    StdioSubprocessTransport::spawn_test_harness()
}

/// Cancellation state shared by the host, transport, and in-process peer.
#[derive(Clone, Debug)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Creates a token whose cancellation state can be observed across threads.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns whether the host has revoked or canceled the active request.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Marks the request canceled before any later response can commit.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Default for CancellationToken {
    /// Creates an active request token.
    fn default() -> Self {
        Self::new()
    }
}

/// Duplex request transport used by the host to call one extension runtime.
pub trait PluginRpcTransport: fmt::Debug + Send + Sync {
    /// Exchanges one bounded request while observing mid-flight cancellation.
    fn exchange(
        &self,
        request: &PluginRpcRequest,
        cancellation: &CancellationToken,
    ) -> Result<PluginRpcResponse, PluginHostError>;

    /// Interrupts the matching active request when the host revokes its capability.
    fn cancel(&self, request_id: RequestId);

    /// Restarts a faulted runtime when the transport owns a supervised process.
    fn restart(&self) -> Result<(), PluginHostError> {
        Ok(())
    }

    /// Returns process heartbeat age when this transport supervises an OS child.
    fn heartbeat_age(&self) -> Option<Duration> {
        None
    }

    /// Returns whether the transport's peer is still available.
    fn is_alive(&self) -> bool {
        true
    }
}

/// Request peer for a real in-process duplex channel.
#[derive(Debug)]
pub struct PluginRpcPeer {
    requests: Mutex<Receiver<PluginRpcCall>>,
}

impl PluginRpcPeer {
    /// Waits for one request with a caller-selected bound and no host lock held.
    pub fn receive_timeout(
        &self,
        timeout: Duration,
    ) -> Result<PluginRpcCall, PluginPeerReceiveError> {
        match lock(&self.requests).recv_timeout(timeout) {
            Ok(call) => Ok(call),
            Err(RecvTimeoutError::Timeout) => Err(PluginPeerReceiveError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Err(PluginPeerReceiveError::Disconnected),
        }
    }
}

/// Typed result of a bounded in-process peer receive.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginPeerReceiveError {
    /// No request arrived before the supplied timeout.
    Timeout,
    /// The host closed the in-process request channel.
    Disconnected,
}

/// One peer-visible request and its one-shot response channel.
#[derive(Debug)]
pub struct PluginRpcCall {
    request: PluginRpcRequest,
    cancellation: CancellationToken,
    response: Sender<PluginRpcResponse>,
}

impl PluginRpcCall {
    /// Returns the decoded request that the extension peer must handle.
    #[must_use]
    pub const fn request(&self) -> &PluginRpcRequest {
        &self.request
    }

    /// Returns whether the host canceled this request before commit.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Sends one response and rejects stale ids or canceled calls.
    pub fn respond(self, response: PluginRpcResponse) -> Result<(), PluginHostError> {
        if self.is_cancelled() {
            return Err(PluginHostError::Cancelled);
        }
        if response.request_id() != self.request.request_id() {
            return Err(PluginHostError::ProtocolViolation);
        }
        self.response
            .send(response)
            .map_err(|_| PluginHostError::TransportClosed)
    }
}

/// Host half of a bounded in-process duplex RPC channel.
#[derive(Debug)]
pub struct InProcessDuplexTransport {
    requests: Sender<PluginRpcCall>,
}

impl InProcessDuplexTransport {
    /// Creates a host transport and extension peer connected by one duplex channel.
    #[must_use]
    pub fn pair() -> (Self, PluginRpcPeer) {
        let (requests, receiver) = mpsc::channel();
        (
            Self { requests },
            PluginRpcPeer {
                requests: Mutex::new(receiver),
            },
        )
    }
}

impl PluginRpcTransport for InProcessDuplexTransport {
    /// Sends one request and polls its one-shot channel so cancellation stays responsive.
    fn exchange(
        &self,
        request: &PluginRpcRequest,
        cancellation: &CancellationToken,
    ) -> Result<PluginRpcResponse, PluginHostError> {
        let (response, receiver) = mpsc::channel();
        self.requests
            .send(PluginRpcCall {
                request: request.clone(),
                cancellation: cancellation.clone(),
                response,
            })
            .map_err(|_| PluginHostError::TransportClosed)?;
        let deadline = Instant::now()
            + Duration::from_millis(
                kode_core::services::ExtensionQuotas::default().heartbeat_timeout_ms,
            );
        loop {
            if cancellation.is_cancelled() {
                return Err(PluginHostError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(PluginHostError::HeartbeatTimeout);
            }
            match receiver.recv_timeout(remaining.min(Duration::from_millis(10))) {
                Ok(result) => return Ok(result),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(PluginHostError::TransportClosed);
                }
            }
        }
    }

    /// The shared token performs in-process cancellation without closing other calls.
    fn cancel(&self, _request_id: RequestId) {}
}

/// Locks a transport field and recovers its inner state after peer-thread poisoning.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
