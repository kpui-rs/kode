// @author kongweiguang
#![cfg(test)]

use std::sync::Arc;
use std::time::Duration;

use kode_core::services::{CancellationToken, DocumentId};
use serde_json::{Value, json};

use crate::{
    AnalysisStamp, ChannelPeer, ChannelTransport, JsonRpcMessage, JsonRpcNotification,
    JsonRpcRequest, JsonRpcResponse, LspSession, LspWorkspaceSync, PositionEncodingKind,
};

pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const QUIET_TIMEOUT: Duration = Duration::from_millis(40);

/// Owns one initialized fake server pair and its workspace synchronization facade.
pub(super) struct FakeLsp {
    pub(super) session: Arc<LspSession>,
    pub(super) peer: ChannelPeer,
    pub(super) workspace: LspWorkspaceSync,
}

/// Initializes a duplex fake LSP peer with the requested position encoding.
pub(super) fn start(encoding: PositionEncodingKind) -> FakeLsp {
    let (transport, peer) = ChannelTransport::pair();
    let session = Arc::new(
        LspSession::new(Arc::new(transport))
            .unwrap_or_else(|error| panic!("session creation failed: {error:?}")),
    );
    let mut pending = session
        .initialize(
            json!({"capabilities": {}}),
            REQUEST_TIMEOUT,
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("initialize request failed: {error:?}"));
    let request = expect_request(&peer, "initialize");
    assert_eq!(
        request
            .params
            .as_ref()
            .and_then(|value| value.pointer("/capabilities/general/positionEncodings"))
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(3)
    );
    reply_result(
        &peer,
        &request,
        json!({"capabilities":{"positionEncoding":encoding.as_lsp_str()}}),
    );
    let initialized = pending
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("initialize response failed: {error:?}"));
    assert_eq!(
        session.accept_initialize_response(&initialized.response),
        Ok(encoding)
    );
    expect_notification(&peer, "initialized");
    let workspace = LspWorkspaceSync::new(Arc::clone(&session));
    FakeLsp {
        session,
        peer,
        workspace,
    }
}

/// Receives one message from the fake server's client-facing duplex endpoint.
pub(super) fn receive(peer: &ChannelPeer) -> JsonRpcMessage {
    peer.receive(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("fake server receive failed: {error:?}"))
        .unwrap_or_else(|| panic!("fake server receive timed out"))
}

/// Receives a request and checks its exact LSP method name.
pub(super) fn expect_request(peer: &ChannelPeer, method: &str) -> JsonRpcRequest {
    let JsonRpcMessage::Request(request) = receive(peer) else {
        panic!("expected {method} request");
    };
    assert_eq!(request.method, method);
    request
}

/// Receives a notification and checks its exact LSP method name.
pub(super) fn expect_notification(peer: &ChannelPeer, method: &str) -> JsonRpcNotification {
    let JsonRpcMessage::Notification(notification) = receive(peer) else {
        panic!("expected {method} notification");
    };
    assert_eq!(notification.method, method);
    notification
}

/// Answers one fake-server request with a successful JSON result.
pub(super) fn reply_result(peer: &ChannelPeer, request: &JsonRpcRequest, result: Value) {
    peer.send(&JsonRpcMessage::Response(JsonRpcResponse {
        id: request.id.clone(),
        result: Some(result),
        error: None,
    }))
    .unwrap_or_else(|error| panic!("fake server response failed: {error:?}"));
}

/// Creates the next analysis stamp for a document in the active fake-server generation.
pub(super) fn stamp(session: &LspSession, document_id: DocumentId, revision: u64) -> AnalysisStamp {
    session.analysis_stamp(document_id, revision, 0, 0, 1)
}

/// Opens one eligible source document and consumes its `didOpen` notification.
pub(super) fn open_document(
    fake: &FakeLsp,
    document_id: DocumentId,
    revision: u64,
    uri: &str,
    text: &str,
) -> AnalysisStamp {
    let stamp = stamp(&fake.session, document_id, revision);
    let eligibility = fake
        .workspace
        .did_open(stamp, uri, "rust", text)
        .unwrap_or_else(|error| panic!("didOpen failed: {error:?}"));
    assert!(eligibility.is_eligible());
    let opened = expect_notification(&fake.peer, "textDocument/didOpen");
    assert_eq!(
        opened
            .params
            .as_ref()
            .and_then(|value| value.pointer("/textDocument/uri"))
            .and_then(Value::as_str),
        Some(uri)
    );
    stamp
}

/// Confirms no synchronization message was emitted for an ineligible document.
pub(super) fn assert_quiet(peer: &ChannelPeer) {
    assert_eq!(peer.receive(QUIET_TIMEOUT), Ok(None));
}
