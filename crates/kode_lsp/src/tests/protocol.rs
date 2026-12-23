// @author kongweiguang
#![cfg(test)]

use serde_json::json;

use crate::{
    CancelRequestParams, ChannelTransport, DiagnosticsParams, DidChangeIncrementalParams,
    DidChangeParams, DidCloseParams, DidOpenParams, DidSaveParams, FrameError, JsonRpcError,
    JsonRpcMessage, JsonRpcResponse, LspError, LspPosition, LspRange, LspTransport, MAX_BODY_BYTES,
    RequestId, RpcId, TextDocumentContentChangeEvent,
};

/// Checks a typed envelope through the Value-only JSON boundary in both directions.
fn assert_round_trip(message: JsonRpcMessage) {
    let value = message
        .to_value()
        .unwrap_or_else(|error| panic!("encode failed: {error:?}"));
    assert_eq!(JsonRpcMessage::from_value(value), Ok(message));
}

/// Round-trips initialize and shutdown requests without serde-derived wire structs.
#[test]
fn typed_initialize_and_shutdown_round_trip() {
    assert_round_trip(
        JsonRpcMessage::request(
            RequestId::new(7),
            "initialize",
            Some(json!({"processId": 24, "capabilities": {"general": {}}})),
        )
        .unwrap_or_else(|error| panic!("request build failed: {error:?}")),
    );
    assert_round_trip(
        JsonRpcMessage::request(RequestId::new(8), "shutdown", None)
            .unwrap_or_else(|error| panic!("request build failed: {error:?}")),
    );
}

/// Round-trips cancelRequest, didOpen, and didChange with explicit typed parameters.
#[test]
fn typed_cancel_and_document_notifications_round_trip() {
    let cancel = CancelRequestParams {
        id: RequestId::new(9),
    };
    let cancel_value = cancel
        .to_value()
        .unwrap_or_else(|error| panic!("cancel encode failed: {error:?}"));
    assert_eq!(CancelRequestParams::from_value(&cancel_value), Ok(cancel));
    assert_round_trip(JsonRpcMessage::notification(
        "$/cancelRequest",
        Some(cancel_value),
    ));

    let opened = DidOpenParams {
        uri: "file:///sample.rs".into(),
        language_id: "rust".into(),
        version: 1,
        text: "fn main() {}".into(),
    };
    let open_value = opened.to_value();
    assert_eq!(DidOpenParams::from_value(&open_value), Ok(opened));
    assert_round_trip(JsonRpcMessage::notification(
        "textDocument/didOpen",
        Some(open_value),
    ));

    let changed = DidChangeParams {
        uri: "file:///sample.rs".into(),
        version: 2,
        text: "fn main() { println!(\"ready\"); }".into(),
    };
    let change_value = changed.to_value();
    assert_eq!(DidChangeParams::from_value(&change_value), Ok(changed));
    assert_round_trip(JsonRpcMessage::notification(
        "textDocument/didChange",
        Some(change_value),
    ));
}

/// Round-trips diagnostics notifications and structured JSON-RPC error responses.
#[test]
fn typed_diagnostics_and_error_response_round_trip() {
    let diagnostics = json!({
        "uri": "file:///sample.rs",
        "version": 3,
        "diagnostics": [{"message": "unused", "severity": 2}]
    });
    let parsed = DiagnosticsParams::from_value(&diagnostics)
        .unwrap_or_else(|error| panic!("diagnostics parse failed: {error:?}"));
    assert_eq!(parsed.uri, "file:///sample.rs");
    assert_eq!(parsed.version, Some(3));
    assert_eq!(parsed.diagnostics.len(), 1);
    assert_round_trip(JsonRpcMessage::notification(
        "textDocument/publishDiagnostics",
        Some(diagnostics),
    ));

    assert_round_trip(JsonRpcMessage::Response(JsonRpcResponse {
        id: RpcId::Number(11),
        result: None,
        error: Some(JsonRpcError {
            code: -32601,
            message: "method not found".into(),
            data: Some(json!({"method": "workspace/example"})),
        }),
    }));
}

/// Round-trips incremental change, save, and close lifecycle payloads through typed values.
#[test]
fn typed_incremental_save_and_close_round_trip() {
    let incremental = DidChangeIncrementalParams {
        uri: "file:///sample.rs".into(),
        version: 2,
        changes: vec![TextDocumentContentChangeEvent {
            range: Some(LspRange {
                start: LspPosition {
                    line: 0,
                    character: 1,
                },
                end: LspPosition {
                    line: 0,
                    character: 2,
                },
            }),
            range_length: Some(1),
            text: "x".into(),
        }],
    };
    let decoded = DidChangeIncrementalParams::from_value(&incremental.to_value())
        .unwrap_or_else(|error| panic!("incremental decode failed: {error:?}"));
    assert_eq!(decoded.uri, incremental.uri);
    assert_eq!(decoded.version, incremental.version);
    assert_eq!(decoded.changes.len(), 1);
    assert_eq!(decoded.changes[0].range_length, Some(1));
    assert_eq!(decoded.changes[0].text, "x");

    let saved = DidSaveParams {
        uri: "file:///sample.rs".into(),
        text: Some("saved".into()),
    };
    let decoded = DidSaveParams::from_value(&saved.to_value())
        .unwrap_or_else(|error| panic!("save decode failed: {error:?}"));
    assert_eq!(decoded.uri, saved.uri);
    assert_eq!(decoded.text.as_deref(), Some("saved"));

    let closed = DidCloseParams {
        uri: "file:///sample.rs".into(),
    };
    let decoded = DidCloseParams::from_value(&closed.to_value())
        .unwrap_or_else(|error| panic!("close decode failed: {error:?}"));
    assert_eq!(decoded.uri, closed.uri);
}

/// Accepts unknown notification method names while keeping the typed envelope valid.
#[test]
fn unknown_notifications_are_valid_protocol_messages() {
    let message =
        JsonRpcMessage::notification("$/unknownFutureNotification", Some(json!({"x": 1})));
    assert_round_trip(message);
}

/// Stops outgoing JSON serialization at the hard 16 MiB body ceiling.
#[test]
fn oversized_outgoing_json_body_is_rejected_at_the_cap() {
    let (transport, _peer) = ChannelTransport::pair();
    let message = JsonRpcMessage::notification(
        "workspace/example",
        Some(json!({"payload": "x".repeat(MAX_BODY_BYTES)})),
    );
    assert_eq!(
        transport.send(&message),
        Err(LspError::Frame(FrameError::BodyTooLarge))
    );
}

/// Rejects malformed JSON bodies at the transport boundary without stopping the process.
#[test]
fn malformed_json_body_is_a_structured_transport_error() {
    let (transport, peer) = ChannelTransport::pair();
    peer.send_raw_body(b"{broken".to_vec())
        .unwrap_or_else(|error| panic!("raw body injection failed: {error:?}"));
    assert!(matches!(
        transport.receive(std::time::Duration::from_secs(1)),
        Err(LspError::Json(_))
    ));
}

/// Rejects malformed response envelopes with both or neither result and error.
#[test]
fn response_requires_exactly_one_payload() {
    let both = json!({"jsonrpc":"2.0", "id":1, "result":null, "error":{"code":-1,"message":"bad"}});
    let neither = json!({"jsonrpc":"2.0", "id":1});
    assert!(JsonRpcMessage::from_value(both).is_err());
    assert!(JsonRpcMessage::from_value(neither).is_err());
}
