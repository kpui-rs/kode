// @author kongweiguang
#![cfg(test)]

use std::sync::Arc;
use std::time::Duration;

use kode_core::services::{CancellationToken, DocumentId};
use serde_json::{Value, json};

use crate::{
    ChannelPeer, ChannelTransport, DiagnosticsStore, JsonRpcMessage, JsonRpcResponse, LspSession,
    LspWorkspaceSync, MAX_DIAGNOSTICS_PER_DOCUMENT, MAX_SYNC_BYTES, MAX_SYNC_LINES, TextEdit,
    Utf8Position, Utf8Range,
};

const URI: &str = "file:///workspace/lifecycle.rs";

/// Creates an LSP session paired with a bounded fake server endpoint.
fn session_pair() -> (Arc<LspSession>, ChannelPeer) {
    let (transport, peer) = ChannelTransport::pair();
    let session = LspSession::new(Arc::new(transport))
        .unwrap_or_else(|error| panic!("session create failed: {error:?}"));
    (Arc::new(session), peer)
}

/// Receives one server-side message with a bounded dispatcher wait.
fn receive(peer: &ChannelPeer) -> JsonRpcMessage {
    peer.receive(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("peer receive failed: {error:?}"))
        .unwrap_or_else(|| panic!("peer receive timed out"))
}

/// Completes initialization with UTF-16 as the negotiated coordinate encoding.
fn initialize(session: &LspSession, peer: &ChannelPeer) {
    let mut pending = session
        .initialize(
            json!({"capabilities": {}}),
            Duration::from_secs(2),
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("initialize failed: {error:?}"));
    let JsonRpcMessage::Request(request) = receive(peer) else {
        panic!("expected initialize request");
    };
    peer.send(&JsonRpcMessage::Response(JsonRpcResponse {
        id: request.id,
        result: Some(json!({"capabilities":{"positionEncoding":"utf-16"}})),
        error: None,
    }))
    .unwrap_or_else(|error| panic!("initialize reply failed: {error:?}"));
    let response = pending
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("initialize result failed: {error:?}"));
    session
        .accept_initialize_response(&response.response)
        .unwrap_or_else(|error| panic!("initialize accept failed: {error:?}"));
    let JsonRpcMessage::Notification(ready) = receive(peer) else {
        panic!("expected initialized notification");
    };
    assert_eq!(ready.method, "initialized");
}

/// Runs initialize, open, incremental change, save, and close through `ChannelTransport`.
#[test]
fn workspace_lifecycle_runs_initialize_open_incremental_save_close() {
    let (session, peer) = session_pair();
    initialize(&session, &peer);
    let workspace = LspWorkspaceSync::new(Arc::clone(&session));
    let document_id = DocumentId::new(810);
    let first = session.analysis_stamp(document_id, 1, 0, 0, 1);
    assert!(
        workspace
            .did_open(first, URI, "rust", "abc")
            .unwrap_or_else(|error| panic!("didOpen failed: {error:?}"))
            .is_eligible()
    );
    let JsonRpcMessage::Notification(opened) = receive(&peer) else {
        panic!("expected didOpen");
    };
    assert_eq!(opened.method, "textDocument/didOpen");

    let second = session.analysis_stamp(document_id, 2, 0, 0, 1);
    let range = Utf8Range::new(Utf8Position::new(0, 1), Utf8Position::new(0, 2))
        .unwrap_or_else(|error| panic!("change range failed: {error:?}"));
    assert!(
        workspace
            .did_change_incremental(second, &[TextEdit::new(range, "B")])
            .unwrap_or_else(|error| panic!("incremental change failed: {error:?}"))
            .is_eligible()
    );
    let JsonRpcMessage::Notification(changed) = receive(&peer) else {
        panic!("expected didChange");
    };
    assert_eq!(changed.method, "textDocument/didChange");
    assert_eq!(
        changed
            .params
            .as_ref()
            .and_then(|value| value.pointer("/contentChanges/0/range/start/character"))
            .and_then(Value::as_u64),
        Some(1)
    );
    assert_eq!(
        changed
            .params
            .as_ref()
            .and_then(|value| value.pointer("/contentChanges/0/range/end/character"))
            .and_then(Value::as_u64),
        Some(2)
    );

    workspace
        .did_save(second, None)
        .unwrap_or_else(|error| panic!("didSave failed: {error:?}"));
    let JsonRpcMessage::Notification(saved) = receive(&peer) else {
        panic!("expected didSave");
    };
    assert_eq!(saved.method, "textDocument/didSave");

    assert!(
        workspace
            .did_close(second)
            .unwrap_or_else(|error| panic!("didClose failed: {error:?}"))
    );
    let JsonRpcMessage::Notification(closed) = receive(&peer) else {
        panic!("expected didClose");
    };
    assert_eq!(closed.method, "textDocument/didClose");
}

/// Ensures byte- and line-oversized documents never emit open or change notifications.
#[test]
fn oversized_byte_and_line_documents_emit_no_open_or_change() {
    let (session, peer) = session_pair();
    initialize(&session, &peer);
    let workspace = LspWorkspaceSync::new(Arc::clone(&session));

    let byte_stamp = session.analysis_stamp(DocumentId::new(811), 1, 0, 0, 1);
    let byte_oversized = "x".repeat(MAX_SYNC_BYTES + 1);
    let byte_result = workspace
        .did_open(byte_stamp, "file:///byte-large", "text", byte_oversized)
        .unwrap_or_else(|error| panic!("oversized byte open failed: {error:?}"));
    assert!(!byte_result.is_eligible());
    assert_eq!(peer.receive(Duration::from_millis(40)), Ok(None));

    let line_stamp = session.analysis_stamp(DocumentId::new(812), 1, 0, 0, 1);
    let line_oversized = "\n".repeat(MAX_SYNC_LINES);
    let line_result = workspace
        .did_open(line_stamp, "file:///line-large", "text", line_oversized)
        .unwrap_or_else(|error| panic!("oversized line open failed: {error:?}"));
    assert!(!line_result.is_eligible());
    assert_eq!(peer.receive(Duration::from_millis(40)), Ok(None));

    let eligible_stamp = session.analysis_stamp(DocumentId::new(813), 1, 0, 0, 1);
    workspace
        .did_open(eligible_stamp, "file:///change-large", "text", "x")
        .unwrap_or_else(|error| panic!("small open failed: {error:?}"));
    let JsonRpcMessage::Notification(opened) = receive(&peer) else {
        panic!("expected eligible didOpen");
    };
    assert_eq!(opened.method, "textDocument/didOpen");
    let too_many_bytes = session.analysis_stamp(eligible_stamp.document_id, 2, 0, 0, 1);
    assert!(
        !workspace
            .did_change_full(too_many_bytes, "x".repeat(MAX_SYNC_BYTES + 1))
            .unwrap_or_else(|error| panic!("oversized change failed: {error:?}"))
            .is_eligible()
    );
    assert_eq!(peer.receive(Duration::from_millis(40)), Ok(None));

    let line_doc = session.analysis_stamp(DocumentId::new(814), 1, 0, 0, 1);
    workspace
        .did_open(line_doc, "file:///change-lines", "text", "x")
        .unwrap_or_else(|error| panic!("line sample open failed: {error:?}"));
    let JsonRpcMessage::Notification(opened) = receive(&peer) else {
        panic!("expected line sample didOpen");
    };
    assert_eq!(opened.method, "textDocument/didOpen");
    let too_many_lines = session.analysis_stamp(line_doc.document_id, 2, 0, 0, 1);
    assert!(
        !workspace
            .did_change_full(too_many_lines, "\n".repeat(MAX_SYNC_LINES))
            .unwrap_or_else(|error| panic!("oversized line change failed: {error:?}"))
            .is_eligible()
    );
    assert_eq!(peer.receive(Duration::from_millis(40)), Ok(None));
}

/// Retains at most 5,000 diagnostics and ignores stale server document versions.
#[test]
fn diagnostics_store_caps_per_document_and_suppresses_stale_versions() {
    let (session, peer) = session_pair();
    initialize(&session, &peer);
    let workspace = LspWorkspaceSync::new(Arc::clone(&session));
    let stamp = session.analysis_stamp(DocumentId::new(815), 7, 0, 0, 3);
    workspace
        .did_open(stamp, URI, "rust", "x")
        .unwrap_or_else(|error| panic!("didOpen failed: {error:?}"));
    let JsonRpcMessage::Notification(opened) = receive(&peer) else {
        panic!("expected didOpen");
    };
    assert_eq!(opened.method, "textDocument/didOpen");

    let diagnostic = json!({
        "range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},
        "severity":2,
        "message":"sample"
    });
    let diagnostics = vec![diagnostic; MAX_DIAGNOSTICS_PER_DOCUMENT + 1];
    peer.send(&JsonRpcMessage::notification(
        "textDocument/publishDiagnostics",
        Some(json!({"uri":URI,"version":7,"diagnostics":diagnostics})),
    ))
    .unwrap_or_else(|error| panic!("diagnostics send failed: {error:?}"));
    let store = DiagnosticsStore::default();
    let mut published = 0_usize;
    for _ in 0..100 {
        published += workspace
            .drain_diagnostics(&store)
            .unwrap_or_else(|error| panic!("diagnostics drain failed: {error:?}"));
        if published != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(published, 1);
    let snapshot = store
        .snapshot(stamp.document_id, stamp)
        .unwrap_or_else(|| panic!("diagnostic snapshot missing"));
    assert_eq!(snapshot.0, 7);
    assert_eq!(snapshot.1.len(), MAX_DIAGNOSTICS_PER_DOCUMENT);
    assert!(snapshot.2);

    peer.send(&JsonRpcMessage::notification(
        "textDocument/publishDiagnostics",
        Some(json!({"uri":URI,"version":6,"diagnostics":[]})),
    ))
    .unwrap_or_else(|error| panic!("stale diagnostics send failed: {error:?}"));
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(workspace.drain_diagnostics(&store), Ok(0));
    let after_stale = store
        .snapshot(stamp.document_id, stamp)
        .unwrap_or_else(|| panic!("diagnostics disappeared after stale publication"));
    assert_eq!(after_stale.1.len(), MAX_DIAGNOSTICS_PER_DOCUMENT);
}
