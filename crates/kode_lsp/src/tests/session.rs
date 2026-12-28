// @author kongweiguang
#![cfg(test)]

use std::sync::Arc;
use std::time::Duration;

use kode_core::services::{CancellationToken, DocumentId, RequestId};
use serde_json::json;

use crate::{
    AnalysisStamp, ChannelPeer, ChannelTransport, DidOpenParams, JsonRpcMessage, JsonRpcResponse,
    LspError, LspSession, PositionEncodingKind, RpcId, StdioTransport, SyncEligibility,
    TextDocumentSyncKind,
};

/// Creates a session and fake server pair with independently owned endpoints.
fn session_pair() -> (LspSession, ChannelPeer) {
    let (transport, peer) = ChannelTransport::pair();
    let session = LspSession::new(Arc::new(transport))
        .unwrap_or_else(|error| panic!("session creation failed: {error:?}"));
    (session, peer)
}

/// Receives one fake-server message with enough time for the dispatcher thread to run.
fn receive(peer: &ChannelPeer) -> JsonRpcMessage {
    peer.receive(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("peer receive failed: {error:?}"))
        .unwrap_or_else(|| panic!("peer receive timed out"))
}

/// Builds a response with an explicit integer JSON-RPC identifier.
fn response(id: RequestId, result: serde_json::Value) -> JsonRpcMessage {
    JsonRpcMessage::Response(JsonRpcResponse {
        id: RpcId::Number(id.raw() as u64),
        result: Some(result),
        error: None,
    })
}

/// Creates and publishes a current stamp for a compact fake document.
fn publish_stamp(session: &LspSession, revision: u64, language_revision: u64) -> AnalysisStamp {
    let stamp = session.analysis_stamp(DocumentId::new(22), revision, 3, 5, language_revision);
    session
        .set_current_stamp(stamp)
        .unwrap_or_else(|error| panic!("stamp publish failed: {error:?}"));
    stamp
}

/// Completes initialization with a negotiated UTF-8 server capability.
fn initialize_utf8(session: &LspSession, peer: &ChannelPeer) {
    let mut initialize = session
        .initialize(
            json!({"capabilities": {}}),
            Duration::from_secs(2),
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("initialize failed: {error:?}"));
    let JsonRpcMessage::Request(request) = receive(peer) else {
        panic!("expected initialize request");
    };
    assert_eq!(request.method, "initialize");
    assert_eq!(
        request
            .params
            .as_ref()
            .and_then(|value| value.pointer("/capabilities/general/positionEncodings"))
            .and_then(serde_json::Value::as_array)
            .map(Vec::len),
        Some(3)
    );
    peer.send(&response(
        request
            .id
            .request_id()
            .unwrap_or_else(|| panic!("numeric id expected")),
        json!({"capabilities": {"positionEncoding": "utf-8"}}),
    ))
    .unwrap_or_else(|error| panic!("initialize response send failed: {error:?}"));
    let initialized = initialize
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("initialize response failed: {error:?}"));
    assert_eq!(
        session.accept_initialize_response(&initialized.response),
        Ok(PositionEncodingKind::Utf8)
    );
    let JsonRpcMessage::Notification(ready) = receive(peer) else {
        panic!("expected initialized notification");
    };
    assert_eq!(ready.method, "initialized");
}

/// Opens the sample document and returns its active analysis stamp.
fn open_sample_document(session: &LspSession, peer: &ChannelPeer) -> AnalysisStamp {
    let stamp = publish_stamp(session, 1, 7);
    assert_eq!(
        session.did_open(
            stamp,
            DidOpenParams {
                uri: "file:///sample.rs".into(),
                language_id: "rust".into(),
                version: 1,
                text: "fn main() {}".into(),
            },
        ),
        Ok(SyncEligibility::Eligible {
            bytes: 12,
            lines: 1,
        })
    );
    let JsonRpcMessage::Notification(opened) = receive(peer) else {
        panic!("expected didOpen notification");
    };
    assert_eq!(opened.method, "textDocument/didOpen");
    stamp
}

/// Runs initialize, document open, request cancellation, EOF failure, and generation restart.
#[test]
fn fake_session_initializes_opens_cancels_crashes_and_restarts() {
    let (session, mut peer) = session_pair();
    initialize_utf8(&session, &peer);
    let stamp = open_sample_document(&session, &peer);

    let mut cancelled = session
        .request(
            "textDocument/hover",
            Some(json!({"textDocument": {"uri":"file:///sample.rs"}})),
            Some(stamp),
            Duration::from_secs(3),
        )
        .unwrap_or_else(|error| panic!("hover request failed: {error:?}"));
    let JsonRpcMessage::Request(sent) = receive(&peer) else {
        panic!("expected hover request");
    };
    assert_eq!(sent.method, "textDocument/hover");
    assert!(cancelled.cancel());
    let JsonRpcMessage::Notification(cancel) = receive(&peer) else {
        panic!("expected cancel notification");
    };
    assert_eq!(cancel.method, "$/cancelRequest");
    assert_eq!(
        cancelled.recv_timeout(Duration::from_secs(1)),
        Err(LspError::Cancelled)
    );

    let mut pending = session
        .request(
            "workspace/symbol",
            Some(json!({"query":"main"})),
            None,
            Duration::from_secs(5),
        )
        .unwrap_or_else(|error| panic!("symbol request failed: {error:?}"));
    let JsonRpcMessage::Request(pending_wire) = receive(&peer) else {
        panic!("expected pending request");
    };
    assert_eq!(pending_wire.method, "workspace/symbol");
    let mut second_pending = session
        .request(
            "workspace/executeCommand",
            Some(json!({"command":"noop"})),
            None,
            Duration::from_secs(5),
        )
        .unwrap_or_else(|error| panic!("second request failed: {error:?}"));
    let JsonRpcMessage::Request(second_wire) = receive(&peer) else {
        panic!("expected second pending request");
    };
    assert_eq!(second_wire.method, "workspace/executeCommand");
    peer.close_server_output();
    assert_eq!(
        pending.recv_timeout(Duration::from_secs(2)),
        Err(LspError::Disconnected)
    );
    assert_eq!(
        second_pending.recv_timeout(Duration::from_secs(2)),
        Err(LspError::Disconnected)
    );

    let generation = session.server_generation();
    let (next_transport, _next_peer) = ChannelTransport::pair();
    assert_eq!(
        session.restart(Arc::new(next_transport)),
        Ok(generation + 1)
    );
    assert_eq!(session.server_generation(), generation + 1);
}

/// Starts a real Windows stdio child and exercises bounded shutdown cleanup.
#[cfg(windows)]
#[test]
fn stdio_transport_spawns_and_shuts_down_child() {
    let transport = StdioTransport::spawn("cmd.exe", &["/d".into(), "/c".into(), "exit 0".into()])
        .unwrap_or_else(|error| panic!("stdio child spawn failed: {error:?}"));
    transport.shutdown_bounded(Duration::from_millis(20));
}

/// Negotiating capabilities records the server sync kind for later document notifications.
#[test]
fn initialize_negotiates_document_sync_kind() {
    let (session, peer) = session_pair();
    let mut initialize = session
        .initialize(
            json!({"capabilities": {}}),
            Duration::from_secs(2),
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("initialize failed: {error:?}"));
    let JsonRpcMessage::Request(request) = receive(&peer) else {
        panic!("expected initialize request");
    };
    peer.send(&response(
        request
            .id
            .request_id()
            .unwrap_or_else(|| panic!("numeric id expected")),
        json!({"capabilities": {"positionEncoding": "utf-8", "textDocumentSync": {"change": 2}}}),
    ))
    .unwrap_or_else(|error| panic!("initialize response send failed: {error:?}"));
    let initialized = initialize
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("initialize response failed: {error:?}"));
    session
        .accept_initialize_response(&initialized.response)
        .unwrap_or_else(|error| panic!("capabilities rejected: {error:?}"));
    assert_eq!(session.sync_kind(), TextDocumentSyncKind::Incremental);
}

/// Graceful shutdown must reap the owned child tree so no orphan server survives.
#[cfg(windows)]
#[test]
fn stdio_shutdown_reaps_owned_child_tree() {
    let transport = StdioTransport::spawn(
        "cmd.exe",
        &["/d".into(), "/c".into(), "ping -n 30 127.0.0.1 >nul".into()],
    )
    .unwrap_or_else(|error| panic!("stdio child spawn failed: {error:?}"));
    let pid = transport
        .child_pid()
        .unwrap_or_else(|| panic!("child pid missing"));
    transport.shutdown_bounded(Duration::from_millis(50));
    let output = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap_or_else(|error| panic!("tasklist failed: {error}"));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        !text.contains(&pid.to_string()),
        "owned child survived shutdown: {text}"
    );
}

mod failures;
mod idle;
