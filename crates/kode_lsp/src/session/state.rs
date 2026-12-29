// @author kongweiguang
#![deny(unsafe_code)]

//! Private session ownership records shared by the facade and dispatcher.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, SyncSender};
use std::time::Instant;

use kode_core::services::{CancellationToken, DocumentId, RequestId};

use crate::client::JsonRpcClient;
use crate::error::LspError;
use crate::hub::{ServerCapabilitiesSummary, TextDocumentSyncKind};
use crate::position::PositionEncodingKind;
use crate::protocol::JsonRpcResponse;
use crate::stamp::AnalysisStamp;
use crate::sync::SyncIneligibilityReason;

/// One diagnostics notification paired with the exact active document stamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StampedDiagnostics {
    /// Current document, language, process, and position-encoding identity.
    pub stamp: AnalysisStamp,
    /// Typed notification parameters with opaque per-diagnostic values preserved.
    pub params: crate::protocol::DiagnosticsParams,
}

/// One JSON-RPC response paired with the analysis identity validated at publication.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StampedResponse {
    /// Document analysis stamp, absent for process-wide lifecycle requests.
    pub stamp: Option<AnalysisStamp>,
    /// Validated JSON-RPC result or server error payload.
    pub response: JsonRpcResponse,
}

pub(super) struct SessionInner {
    pub(super) client: JsonRpcClient,
    pub(super) state: Mutex<SessionState>,
    pub(super) notification_sender: SyncSender<StampedDiagnostics>,
    /// Wakes a dispatcher parked on a disconnected transport so it can observe `restart`.
    pub(super) wake_tx: Sender<()>,
    #[cfg(test)]
    pub(super) dispatch_wakes: std::sync::atomic::AtomicU64,
}

pub(super) struct SessionState {
    pub(super) server_generation: u64,
    pub(super) position_encoding: PositionEncodingKind,
    pub(super) sync_kind: TextDocumentSyncKind,
    pub(super) capabilities: ServerCapabilitiesSummary,
    pub(super) connected: bool,
    pub(super) initialized: bool,
    pub(super) shutdown: bool,
    pub(super) documents: HashMap<DocumentId, DocumentContext>,
    pub(super) pending: HashMap<RequestId, PendingRequest>,
}

pub(super) struct DocumentContext {
    pub(super) stamp: AnalysisStamp,
    pub(super) uri: Option<String>,
    pub(super) version: u64,
    pub(super) synced_stamp: Option<AnalysisStamp>,
    pub(super) sync_ineligible: Option<SyncIneligibilityReason>,
}

pub(super) struct PendingRequest {
    pub(super) stamp: Option<AnalysisStamp>,
    pub(super) deadline: Instant,
    pub(super) cancellation: CancellationToken,
    pub(super) sender: SyncSender<Result<StampedResponse, LspError>>,
}
