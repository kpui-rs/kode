// @author kongweiguang
#![deny(unsafe_code)]

//! Nonblocking session dispatch, request lifecycle, stamp gating, and restart handling.

mod dispatch;
mod initialize;
mod lifecycle;
mod state;

pub use state::{StampedDiagnostics, StampedResponse};

use dispatch::{
    cancel_pending, dispatch_loop, fail_pending_on_restart, lock_recover, validate_current_stamp,
    validate_stamp_header,
};
use state::{DocumentContext, PendingRequest, SessionInner, SessionState};

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use kode_core::services::{CancellationToken, DocumentId, RequestId};

use crate::client::JsonRpcClient;
use crate::error::LspError;
use crate::position::{PositionCodec, PositionEncodingKind};
use crate::protocol::{DidChangeParams, DidOpenParams};
use crate::stamp::AnalysisStamp;
use crate::sync::SyncEligibility;
use crate::transport::LspTransport;

const ACTIVE_DISPATCH_POLL: Duration = Duration::from_millis(10);
const IDLE_DISPATCH_WAIT: Duration = Duration::from_secs(3_600);
const NOTIFICATION_CAPACITY: usize = 64;

/// Session facade whose requests enqueue immediately and return pollable tickets.
pub struct LspSession {
    inner: Arc<SessionInner>,
    notifications: Arc<Mutex<Receiver<StampedDiagnostics>>>,
}

impl std::fmt::Debug for LspSession {
    /// Exposes lifecycle state without exposing pending request payloads.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = lock_recover(&self.inner.state);
        formatter
            .debug_struct("LspSession")
            .field("server_generation", &state.server_generation)
            .field("position_encoding", &state.position_encoding)
            .field("connected", &state.connected)
            .field("pending_requests", &state.pending.len())
            .finish()
    }
}

/// One outstanding response that can be polled or waited on away from the UI thread.
pub struct LspRequest {
    id: RequestId,
    receiver: Receiver<Result<StampedResponse, LspError>>,
    cancellation: CancellationToken,
    session: Weak<SessionInner>,
    cancel_on_drop: bool,
}

impl std::fmt::Debug for LspRequest {
    /// Reports request identity and cancellation state only.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LspRequest")
            .field("id", &self.id)
            .field("cancelled", &self.cancellation.is_cancelled())
            .finish_non_exhaustive()
    }
}

impl LspRequest {
    /// Returns the explicit JSON-RPC request identifier.
    #[must_use]
    pub const fn id(&self) -> RequestId {
        self.id
    }

    /// Requests cancellation atomically with pending-table removal and emits `$/cancelRequest`.
    ///
    /// Removing the entry before setting the shared token prevents `sweep_pending` on the
    /// dispatcher thread from stealing the cancellation and causing a spurious `false` return.
    pub fn cancel(&mut self) -> bool {
        let cancelled = self
            .session
            .upgrade()
            .is_some_and(|session| cancel_pending(&session, self.id));
        if !cancelled {
            self.cancellation.cancel();
        }
        self.cancel_on_drop = false;
        cancelled
    }

    /// Polls without blocking; `None` means the response is still pending.
    pub fn try_result(&mut self) -> Result<Option<StampedResponse>, LspError> {
        match self.receiver.try_recv() {
            Ok(Ok(response)) => {
                self.cancel_on_drop = false;
                Ok(Some(response))
            }
            Ok(Err(error)) => {
                self.cancel_on_drop = false;
                Err(error)
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => {
                self.cancel_on_drop = false;
                Err(LspError::Disconnected)
            }
        }
    }

    /// Waits for at most the caller's duration; timeout leaves the request registered.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<StampedResponse, LspError> {
        match self.receiver.recv_timeout(timeout) {
            Ok(Ok(response)) => {
                self.cancel_on_drop = false;
                Ok(response)
            }
            Ok(Err(error)) => {
                self.cancel_on_drop = false;
                Err(error)
            }
            Err(RecvTimeoutError::Timeout) => Err(LspError::Timeout),
            Err(RecvTimeoutError::Disconnected) => {
                self.cancel_on_drop = false;
                Err(LspError::Disconnected)
            }
        }
    }
}

impl Drop for LspRequest {
    /// Cancels abandoned work so a dropped ticket cannot leak a pending map entry.
    fn drop(&mut self) {
        if self.cancel_on_drop {
            let cancelled = self
                .session
                .upgrade()
                .is_some_and(|session| cancel_pending(&session, self.id));
            if !cancelled {
                self.cancellation.cancel();
            }
        }
    }
}

impl LspSession {
    /// Starts one response dispatcher over a shared transport without blocking callers.
    pub fn new(transport: Arc<dyn LspTransport>) -> Result<Self, LspError> {
        let (notification_sender, notification_receiver) =
            mpsc::sync_channel(NOTIFICATION_CAPACITY);
        let (wake_tx, wake_rx) = mpsc::channel();
        let inner = Arc::new(SessionInner {
            client: JsonRpcClient::new(Arc::clone(&transport)),
            state: Mutex::new(SessionState {
                server_generation: 1,
                position_encoding: PositionEncodingKind::Utf16,
                sync_kind: crate::hub::TextDocumentSyncKind::Full,
                capabilities: crate::hub::ServerCapabilitiesSummary::default(),
                connected: true,
                initialized: false,
                shutdown: false,
                documents: HashMap::new(),
                pending: HashMap::new(),
            }),
            notification_sender,
            wake_tx,
            #[cfg(test)]
            dispatch_wakes: std::sync::atomic::AtomicU64::new(0),
        });
        let weak = Arc::downgrade(&inner);
        thread::Builder::new()
            .name("kode-lsp-dispatch".into())
            .spawn(move || dispatch_loop(weak, wake_rx))
            .map_err(LspError::from_io)?;
        Ok(Self {
            inner,
            notifications: Arc::new(Mutex::new(notification_receiver)),
        })
    }

    /// Returns the active process generation used by all new request stamps.
    #[must_use]
    pub fn server_generation(&self) -> u64 {
        lock_recover(&self.inner.state).server_generation
    }

    /// Returns the negotiated position encoding.
    #[must_use]
    pub fn position_encoding(&self) -> PositionEncodingKind {
        lock_recover(&self.inner.state).position_encoding
    }

    /// Returns whether the underlying transport is currently usable.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        lock_recover(&self.inner.state).connected
    }

    /// Returns the server-advertised document synchronization kind.
    #[must_use]
    pub fn sync_kind(&self) -> crate::hub::TextDocumentSyncKind {
        lock_recover(&self.inner.state).sync_kind
    }

    /// Returns how many times the dispatcher has iterated; used by idle-poll regression tests.
    #[cfg(test)]
    #[must_use]
    pub fn dispatch_wake_count(&self) -> u64 {
        self.inner
            .dispatch_wakes
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Creates a stamp bound to the current process generation and encoding.
    #[must_use]
    pub fn analysis_stamp(
        &self,
        document_id: DocumentId,
        revision: u64,
        source_generation: u64,
        provider_generation: u64,
        language_revision: u64,
    ) -> AnalysisStamp {
        let state = lock_recover(&self.inner.state);
        AnalysisStamp::new(
            document_id,
            revision,
            source_generation,
            provider_generation,
            language_revision,
            state.server_generation,
            state.position_encoding,
        )
    }

    /// Publishes the current source and language revision used by later requests.
    pub fn set_current_stamp(&self, stamp: AnalysisStamp) -> Result<(), LspError> {
        let mut state = lock_recover(&self.inner.state);
        validate_stamp_header(&state, stamp)?;
        let existing = state.documents.get(&stamp.document_id);
        let uri = existing.and_then(|document| document.uri.clone());
        let version = existing.map_or(stamp.revision, |document| {
            if document.stamp.revision == stamp.revision {
                document.version
            } else {
                stamp.revision
            }
        });
        let synced_stamp = existing.and_then(|document| {
            (document.stamp == stamp)
                .then_some(document.synced_stamp)
                .flatten()
        });
        let sync_ineligible = existing.and_then(|document| document.sync_ineligible);
        state.documents.insert(
            stamp.document_id,
            DocumentContext {
                stamp,
                uri,
                version,
                synced_stamp,
                sync_ineligible,
            },
        );
        Ok(())
    }

    /// Returns whether a complete analysis stamp is still active and synchronized.
    pub fn validate_active_stamp(&self, stamp: AnalysisStamp) -> Result<(), LspError> {
        validate_current_stamp(&lock_recover(&self.inner.state), stamp)
    }

    /// Builds the negotiated position codec for one operation or cache key.
    #[must_use]
    pub fn position_codec(&self) -> PositionCodec {
        PositionCodec::new(self.position_encoding())
    }

    /// Sends a request whose response is gated against its optional full analysis stamp.
    pub fn request(
        &self,
        method: impl Into<String>,
        params: Option<Value>,
        stamp: Option<AnalysisStamp>,
        timeout: Duration,
    ) -> Result<LspRequest, LspError> {
        self.request_with_cancellation(method, params, stamp, timeout, CancellationToken::default())
    }

    /// Registers cancellation before sending so even an immediate response is tracked safely.
    pub fn request_with_cancellation(
        &self,
        method: impl Into<String>,
        params: Option<Value>,
        stamp: Option<AnalysisStamp>,
        timeout: Duration,
        cancellation: CancellationToken,
    ) -> Result<LspRequest, LspError> {
        let deadline = Instant::now()
            .checked_add(timeout)
            .ok_or_else(|| LspError::Protocol("request timeout is outside Instant range".into()))?;
        if cancellation.is_cancelled() {
            return Err(LspError::Cancelled);
        }
        let mut state = lock_recover(&self.inner.state);
        if !state.connected {
            return Err(LspError::Disconnected);
        }
        if let Some(stamp) = stamp {
            validate_current_stamp(&state, stamp)?;
        }
        let id = self.inner.client.allocate_id()?;
        let (sender, receiver) = mpsc::sync_channel(1);
        state.pending.insert(
            id,
            PendingRequest {
                stamp,
                deadline,
                cancellation: cancellation.clone(),
                sender,
            },
        );
        if let Err(error) = self.inner.client.send_request_with_id(id, method, params) {
            state.pending.remove(&id);
            return Err(error);
        }
        drop(state);
        // Wake an idle dispatcher so it recomputes its wait around the new deadline.
        self.inner.client.transport().wake();
        Ok(LspRequest {
            id,
            receiver,
            cancellation,
            session: Arc::downgrade(&self.inner),
            cancel_on_drop: true,
        })
    }

    /// Cancels one pending request and emits the matching protocol notification.
    pub fn cancel_request(&self, id: RequestId) -> bool {
        cancel_pending(&self.inner, id)
    }

    /// Opens a document only after both synchronization bounds have passed.
    pub fn did_open(
        &self,
        stamp: AnalysisStamp,
        params: DidOpenParams,
    ) -> Result<SyncEligibility, LspError> {
        let eligibility = SyncEligibility::check(&params.text);
        self.set_current_stamp(stamp)?;
        if let Some(reason) = eligibility.reason() {
            if let Some(document) = lock_recover(&self.inner.state)
                .documents
                .get_mut(&stamp.document_id)
            {
                document.sync_ineligible = Some(reason);
            }
            return Ok(eligibility);
        }
        self.inner
            .client
            .send_notification("textDocument/didOpen", Some(params.to_value()))?;
        let mut state = lock_recover(&self.inner.state);
        state.documents.insert(
            stamp.document_id,
            DocumentContext {
                stamp,
                uri: Some(params.uri),
                version: params.version,
                synced_stamp: Some(stamp),
                sync_ineligible: None,
            },
        );
        Ok(eligibility)
    }

    /// Sends a full-text change only when the complete replacement remains eligible.
    pub fn did_change(
        &self,
        stamp: AnalysisStamp,
        params: DidChangeParams,
    ) -> Result<SyncEligibility, LspError> {
        let eligibility = SyncEligibility::check(&params.text);
        self.set_current_stamp(stamp)?;
        if let Some(reason) = eligibility.reason() {
            if let Some(document) = lock_recover(&self.inner.state)
                .documents
                .get_mut(&stamp.document_id)
            {
                document.sync_ineligible = Some(reason);
            }
            return Ok(eligibility);
        }
        if lock_recover(&self.inner.state)
            .documents
            .get(&stamp.document_id)
            .is_some_and(|document| document.uri.is_none())
        {
            return Err(LspError::Protocol(
                "didChange requires a document accepted by didOpen".into(),
            ));
        }
        self.inner
            .client
            .send_notification("textDocument/didChange", Some(params.to_value()))?;
        if let Some(document) = lock_recover(&self.inner.state)
            .documents
            .get_mut(&stamp.document_id)
        {
            document.uri = Some(params.uri);
            document.version = params.version;
            document.synced_stamp = Some(stamp);
            document.sync_ineligible = None;
        }
        Ok(eligibility)
    }

    /// Polls one bounded, freshness-gated diagnostics notification.
    pub fn try_diagnostics(&self) -> Result<Option<StampedDiagnostics>, LspError> {
        let receiver = lock_recover(&self.notifications);
        match receiver.try_recv() {
            Ok(notification) => Ok(Some(notification)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(LspError::Disconnected),
        }
    }

    /// Replaces a failed server transport and advances the generation before new requests.
    pub fn restart(&self, transport: Arc<dyn LspTransport>) -> Result<u64, LspError> {
        let mut state = lock_recover(&self.inner.state);
        let generation = state
            .server_generation
            .checked_add(1)
            .ok_or_else(|| LspError::Protocol("server generation exhausted".into()))?;
        fail_pending_on_restart(&mut state);
        state.server_generation = generation;
        state.position_encoding = PositionEncodingKind::Utf16;
        state.sync_kind = crate::hub::TextDocumentSyncKind::Full;
        state.capabilities = crate::hub::ServerCapabilitiesSummary::default();
        state.connected = true;
        state.initialized = false;
        state.documents.clear();
        let previous = self.inner.client.transport();
        self.inner.client.replace_transport(transport);
        drop(state);
        previous.wake();
        let _ = self.inner.wake_tx.send(());
        Ok(generation)
    }
}

impl Drop for LspSession {
    /// Marks the session shutdown and unblocks any waiting dispatcher or transport worker.
    fn drop(&mut self) {
        {
            let mut state = lock_recover(&self.inner.state);
            state.shutdown = true;
            state.connected = false;
        }
        self.inner.client.transport().shutdown();
        let _ = self.inner.wake_tx.send(());
    }
}
