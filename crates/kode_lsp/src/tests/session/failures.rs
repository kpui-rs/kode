// @author kongweiguang
#![cfg(test)]

use std::sync::Arc;
use std::time::Duration;

use kode_core::services::{CancellationToken, DocumentId};
use serde_json::json;

use crate::{
    ChannelTransport, DidChangeParams, DidOpenParams, JsonRpcError, JsonRpcMessage,
    JsonRpcResponse, LspError, RpcId, SyncEligibility,
};

use super::{publish_stamp, receive, response, session_pair};
/// Drops responses after either the document revision or language configuration advances.
#[test]
fn drops_responses_for_stale_document_and_language_revisions() {
    let (session, peer) = session_pair();
    for (old_revision, old_language, fresh_revision, fresh_language) in [(1, 7, 2, 7), (2, 7, 2, 8)]
    {
        let old_stamp = publish_stamp(&session, old_revision, old_language);
        let mut request = session
            .request(
                "textDocument/completion",
                None,
                Some(old_stamp),
                Duration::from_secs(2),
            )
            .unwrap_or_else(|error| panic!("completion request failed: {error:?}"));
        let JsonRpcMessage::Request(wire) = receive(&peer) else {
            panic!("expected completion request");
        };
        let _fresh = publish_stamp(&session, fresh_revision, fresh_language);
        peer.send(&response(
            wire.id
                .request_id()
                .unwrap_or_else(|| panic!("numeric id expected")),
            json!([]),
        ))
        .unwrap_or_else(|error| panic!("stale response send failed: {error:?}"));
        assert_eq!(
            request.recv_timeout(Duration::from_secs(2)),
            Err(LspError::StaleResponseDropped)
        );
    }
}

/// Drops a pending response when negotiation changes its position-encoding identity.
#[test]
fn drops_response_for_mismatched_position_encoding() {
    let (session, peer) = session_pair();
    let stamp = publish_stamp(&session, 1, 1);
    let mut request = session
        .request(
            "textDocument/definition",
            None,
            Some(stamp),
            Duration::from_secs(2),
        )
        .unwrap_or_else(|error| panic!("definition request failed: {error:?}"));
    let JsonRpcMessage::Request(wire) = receive(&peer) else {
        panic!("expected definition request");
    };
    let capabilities = JsonRpcResponse {
        id: RpcId::Number(0),
        result: Some(json!({"capabilities": {"positionEncoding": "utf-32"}})),
        error: None,
    };
    session
        .accept_initialize_response(&capabilities)
        .unwrap_or_else(|error| panic!("encoding update failed: {error:?}"));
    peer.send(&response(
        wire.id
            .request_id()
            .unwrap_or_else(|| panic!("numeric id expected")),
        json!([]),
    ))
    .unwrap_or_else(|error| panic!("old-encoding response send failed: {error:?}"));
    assert_eq!(
        request.recv_timeout(Duration::from_secs(2)),
        Err(LspError::StaleResponseDropped)
    );
}

/// Makes a manual restart invalidate stamped pending requests before late old-generation data.
#[test]
fn drops_pending_response_from_old_server_generation() {
    let (session, peer) = session_pair();
    let stamp = publish_stamp(&session, 1, 1);
    let mut request = session
        .request(
            "textDocument/references",
            None,
            Some(stamp),
            Duration::from_secs(2),
        )
        .unwrap_or_else(|error| panic!("references request failed: {error:?}"));
    let JsonRpcMessage::Request(wire) = receive(&peer) else {
        panic!("expected references request");
    };
    let (next_transport, _next_peer) = ChannelTransport::pair();
    session
        .restart(Arc::new(next_transport))
        .unwrap_or_else(|error| panic!("restart failed: {error:?}"));
    assert_eq!(
        request.recv_timeout(Duration::from_secs(1)),
        Err(LspError::StaleResponseDropped)
    );
    assert!(matches!(
        peer.send(&response(
            wire.id
                .request_id()
                .unwrap_or_else(|| panic!("numeric id expected")),
            json!([]),
        )),
        Ok(()) | Err(LspError::Disconnected)
    ));
    assert_eq!(
        session
            .request(
                "textDocument/references",
                None,
                Some(stamp),
                Duration::from_secs(1),
            )
            .err(),
        Some(LspError::StampMismatch)
    );
}

/// Confirms unknown server notifications do not stop normal request dispatch.
#[test]
fn ignores_unknown_notifications_and_keeps_session_live() {
    let (session, peer) = session_pair();
    peer.send(&JsonRpcMessage::notification(
        "$/futureNotice",
        Some(json!({"x":1})),
    ))
    .unwrap_or_else(|error| panic!("unknown notification send failed: {error:?}"));
    let mut request = session
        .request("shutdown", None, None, Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("shutdown request failed: {error:?}"));
    let JsonRpcMessage::Request(wire) = receive(&peer) else {
        panic!("expected shutdown request");
    };
    peer.send(&response(
        wire.id
            .request_id()
            .unwrap_or_else(|| panic!("numeric id expected")),
        serde_json::Value::Null,
    ))
    .unwrap_or_else(|error| panic!("shutdown response send failed: {error:?}"));
    assert!(request.recv_timeout(Duration::from_secs(2)).is_ok());
}

/// Checks token cancellation and timeout cleanup each emit a matching remote cancellation.
#[test]
fn cancellation_token_and_timeout_cleanup_requests() {
    let (session, peer) = session_pair();
    let cancellation = CancellationToken::default();
    let mut token_request = session
        .request_with_cancellation(
            "textDocument/rename",
            None,
            None,
            Duration::from_secs(2),
            cancellation.clone(),
        )
        .unwrap_or_else(|error| panic!("rename request failed: {error:?}"));
    let JsonRpcMessage::Request(_) = receive(&peer) else {
        panic!("expected rename request");
    };
    cancellation.cancel();
    assert_eq!(
        token_request.recv_timeout(Duration::from_secs(1)),
        Err(LspError::Cancelled)
    );
    let JsonRpcMessage::Notification(token_cancel) = receive(&peer) else {
        panic!("expected token cancel notification");
    };
    assert_eq!(token_cancel.method, "$/cancelRequest");

    let mut timed = session
        .request(
            "textDocument/codeAction",
            None,
            None,
            Duration::from_millis(30),
        )
        .unwrap_or_else(|error| panic!("code action request failed: {error:?}"));
    let JsonRpcMessage::Request(_) = receive(&peer) else {
        panic!("expected code action request");
    };
    assert_eq!(
        timed.recv_timeout(Duration::from_secs(1)),
        Err(LspError::Timeout)
    );
    let JsonRpcMessage::Notification(timeout_cancel) = receive(&peer) else {
        panic!("expected timeout cancel notification");
    };
    assert_eq!(timeout_cancel.method, "$/cancelRequest");
}

/// Refuses oversized full text, invalidates older work, and sends no sync notification.
#[test]
fn oversized_sync_text_never_emits_document_notifications() {
    let (session, peer) = session_pair();
    let original = session.analysis_stamp(DocumentId::new(2), 1, 0, 0, 1);
    assert!(matches!(
        session.did_open(
            original,
            DidOpenParams {
                uri: "file:///large.txt".into(),
                language_id: "plaintext".into(),
                version: 1,
                text: "x".into(),
            },
        ),
        Ok(SyncEligibility::Eligible { .. })
    ));
    let JsonRpcMessage::Notification(opened) = receive(&peer) else {
        panic!("expected initial didOpen notification");
    };
    assert_eq!(opened.method, "textDocument/didOpen");
    let mut request = session
        .request(
            "textDocument/hover",
            None,
            Some(original),
            Duration::from_secs(2),
        )
        .unwrap_or_else(|error| panic!("hover request failed: {error:?}"));
    let JsonRpcMessage::Request(request_wire) = receive(&peer) else {
        panic!("expected hover request");
    };

    let oversized = session.analysis_stamp(DocumentId::new(2), 2, 0, 0, 1);
    let result = session
        .did_change(
            oversized,
            DidChangeParams {
                uri: "file:///large.txt".into(),
                version: 2,
                text: "x".repeat(crate::MAX_SYNC_BYTES + 1),
            },
        )
        .unwrap_or_else(|error| panic!("eligibility should be returned, not failed: {error:?}"));
    assert!(!result.is_eligible());
    assert_eq!(peer.receive(Duration::from_millis(30)), Ok(None));
    peer.send(&response(
        request_wire
            .id
            .request_id()
            .unwrap_or_else(|| panic!("numeric id expected")),
        json!(null),
    ))
    .unwrap_or_else(|error| panic!("late response send failed: {error:?}"));
    assert_eq!(
        request.recv_timeout(Duration::from_secs(2)),
        Err(LspError::StaleResponseDropped)
    );
    assert!(matches!(
        session.request(
            "textDocument/hover",
            None,
            Some(oversized),
            Duration::from_secs(1)
        ),
        Err(LspError::SyncIneligible(_))
    ));

    let unopened = session.analysis_stamp(DocumentId::new(3), 1, 0, 0, 1);
    assert!(matches!(
        session.did_open(
            unopened,
            DidOpenParams {
                uri: "file:///too-large.txt".into(),
                language_id: "plaintext".into(),
                version: 1,
                text: "x".repeat(crate::MAX_SYNC_BYTES + 1),
            },
        ),
        Ok(SyncEligibility::Ineligible { .. })
    ));
    assert_eq!(peer.receive(Duration::from_millis(30)), Ok(None));
}

/// Publishes only diagnostics that match the open URI and LSP document version.
#[test]
fn diagnostics_notifications_are_version_gated() {
    let (session, peer) = session_pair();
    let stamp = session.analysis_stamp(DocumentId::new(4), 6, 0, 0, 2);
    session
        .did_open(
            stamp,
            DidOpenParams {
                uri: "file:///diag.rs".into(),
                language_id: "rust".into(),
                version: 12,
                text: "fn main() {}".into(),
            },
        )
        .unwrap_or_else(|error| panic!("didOpen failed: {error:?}"));
    let _ = receive(&peer);
    peer.send(&JsonRpcMessage::notification(
        "textDocument/publishDiagnostics",
        Some(json!({"uri":"file:///diag.rs", "version":12, "diagnostics":[{"message":"ok"}]})),
    ))
    .unwrap_or_else(|error| panic!("diagnostics send failed: {error:?}"));
    let diagnostics = (0..100).find_map(|_| {
        let result = session.try_diagnostics().ok().flatten();
        if result.is_none() {
            std::thread::sleep(Duration::from_millis(2));
        }
        result
    });
    assert_eq!(diagnostics.map(|item| item.stamp), Some(stamp));

    peer.send(&JsonRpcMessage::notification(
        "textDocument/publishDiagnostics",
        Some(json!({"uri":"file:///diag.rs", "version":11, "diagnostics":[]})),
    ))
    .unwrap_or_else(|error| panic!("stale diagnostics send failed: {error:?}"));
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(session.try_diagnostics(), Ok(None));
    peer.send(&JsonRpcMessage::notification(
        "textDocument/publishDiagnostics",
        Some(json!({"uri":"file:///diag.rs", "diagnostics":[]})),
    ))
    .unwrap_or_else(|error| panic!("unversioned diagnostics send failed: {error:?}"));
    let unversioned = (0..100).find_map(|_| {
        let result = session.try_diagnostics().ok().flatten();
        if result.is_none() {
            std::thread::sleep(Duration::from_millis(2));
        }
        result
    });
    assert_eq!(unversioned.map(|item| item.stamp), Some(stamp));
}

/// Keeps the JSON-RPC server error payload available to consumers without treating it as transport failure.
#[test]
fn server_error_response_remains_a_typed_response() {
    let (session, peer) = session_pair();
    let mut request = session
        .request(
            "textDocument/formatting",
            None,
            None,
            Duration::from_secs(2),
        )
        .unwrap_or_else(|error| panic!("formatting request failed: {error:?}"));
    let JsonRpcMessage::Request(wire) = receive(&peer) else {
        panic!("expected formatting request");
    };
    peer.send(&JsonRpcMessage::Response(JsonRpcResponse {
        id: wire.id,
        result: None,
        error: Some(JsonRpcError {
            code: -32603,
            message: "formatter failed".into(),
            data: None,
        }),
    }))
    .unwrap_or_else(|error| panic!("error response send failed: {error:?}"));
    let result = request
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|error| {
            panic!("JSON-RPC error is a response, not transport failure: {error:?}")
        });
    assert_eq!(result.response.error.map(|error| error.code), Some(-32603));
}
