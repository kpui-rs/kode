// @author kongweiguang
#![cfg(test)]

use std::thread;
use std::time::Duration;

use kode_core::services::DocumentId;
use serde_json::json;

use crate::{
    CancellationToken, DiagnosticsStore, JsonRpcMessage, LspError, LspFeatureClient,
    MAX_DIAGNOSTICS_PER_DOCUMENT, PositionEncodingKind,
};

use super::harness::{REQUEST_TIMEOUT, expect_request, open_document, reply_result, start};

const URI: &str = "file:///workspace/semantic.rs";

/// Waits for the dispatcher to publish one incoming diagnostics batch into the bounded store.
fn drain_until_published(fake: &super::harness::FakeLsp, store: &DiagnosticsStore) -> usize {
    for _ in 0..200 {
        let count = fake
            .workspace
            .drain_diagnostics(store)
            .unwrap_or_else(|error| panic!("diagnostics drain failed: {error:?}"));
        if count > 0 {
            return count;
        }
        thread::sleep(Duration::from_millis(2));
    }
    panic!("diagnostics notification was not dispatched");
}

/// Enforces the exact per-document cap and rejects a stale server version atomically.
#[test]
fn diagnostics_are_capped_and_stale_versions_are_suppressed() {
    let fake = start(PositionEncodingKind::Utf16);
    let document_id = DocumentId::new(950);
    let stamp = open_document(&fake, document_id, 7, URI, "x");
    let store = DiagnosticsStore::default();
    let diagnostic = json!({
        "range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},
        "severity":2,
        "message":"sample"
    });
    let values = vec![diagnostic; MAX_DIAGNOSTICS_PER_DOCUMENT + 1];
    fake.peer
        .send(&JsonRpcMessage::notification(
            "textDocument/publishDiagnostics",
            Some(json!({"uri":URI,"version":7,"diagnostics":values})),
        ))
        .unwrap_or_else(|error| panic!("diagnostics send failed: {error:?}"));
    assert_eq!(drain_until_published(&fake, &store), 1);
    let snapshot = store
        .snapshot(document_id, stamp)
        .unwrap_or_else(|| panic!("published diagnostic snapshot is missing"));
    assert_eq!(snapshot.0, 7);
    assert_eq!(snapshot.1.len(), MAX_DIAGNOSTICS_PER_DOCUMENT);
    assert!(snapshot.2);

    fake.peer
        .send(&JsonRpcMessage::notification(
            "textDocument/publishDiagnostics",
            Some(json!({"uri":URI,"version":6,"diagnostics":[]})),
        ))
        .unwrap_or_else(|error| panic!("stale diagnostics send failed: {error:?}"));
    thread::sleep(Duration::from_millis(40));
    assert_eq!(
        fake.workspace
            .try_diagnostics()
            .unwrap_or_else(|error| panic!("stale diagnostics receive failed: {error:?}")),
        None
    );
    let after_stale = store
        .snapshot(document_id, stamp)
        .unwrap_or_else(|| panic!("stale version replaced the active diagnostics"));
    assert_eq!(after_stale.1.len(), MAX_DIAGNOSTICS_PER_DOCUMENT);
    assert!(after_stale.2);
}

/// Decodes semantic token deltas across a multi-line jump and rejects malformed tuple lengths.
#[test]
fn semantic_full_decodes_line_jumps_and_rejects_bad_lengths() {
    for encoding in [PositionEncodingKind::Utf16, PositionEncodingKind::Utf8] {
        let fake = start(encoding);
        let document_id = DocumentId::new(if encoding == PositionEncodingKind::Utf8 {
            961
        } else {
            960
        });
        let text = "😀 alpha\nmiddle\n  beta";
        let stamp = open_document(&fake, document_id, 1, URI, text);
        let document = fake
            .workspace
            .snapshot(document_id)
            .unwrap_or_else(|error| panic!("semantic snapshot failed: {error:?}"));
        let client = LspFeatureClient::new(fake.session.clone(), REQUEST_TIMEOUT);
        let mut request = client
            .semantic_tokens(&document, CancellationToken::default())
            .unwrap_or_else(|error| panic!("semantic request failed: {error:?}"));
        let wire = expect_request(&fake.peer, "textDocument/semanticTokens/full");
        let first_column = match encoding {
            PositionEncodingKind::Utf8 => 5,
            PositionEncodingKind::Utf16 => 3,
            PositionEncodingKind::Utf32 => 2,
        };
        reply_result(
            &fake.peer,
            &wire,
            json!({"resultId":"semantic-1","data":[
                0,first_column,5,1,0,
                2,2,4,2,1
            ]}),
        );
        let result = request
            .recv_timeout(REQUEST_TIMEOUT)
            .unwrap_or_else(|error| panic!("semantic response failed: {error:?}"));
        let overlay = result
            .value_for(stamp)
            .unwrap_or_else(|error| panic!("semantic result went stale: {error:?}"));
        assert_eq!(overlay.result_id(), Some("semantic-1"));
        assert_eq!(overlay.tokens().len(), 2);
        assert_eq!(overlay.tokens()[0].line(), 0);
        assert_eq!(overlay.tokens()[0].start(), 5);
        assert_eq!(overlay.tokens()[0].length(), 5);
        assert_eq!(overlay.tokens()[1].line(), 2);
        assert_eq!(overlay.tokens()[1].start(), 2);
        assert_eq!(overlay.tokens()[1].length(), 4);

        let mut malformed = client
            .semantic_tokens(&document, CancellationToken::default())
            .unwrap_or_else(|error| panic!("malformed semantic request failed: {error:?}"));
        let wire = expect_request(&fake.peer, "textDocument/semanticTokens/full");
        reply_result(&fake.peer, &wire, json!({"data":[0,0,1,2]}));
        assert!(matches!(
            malformed.recv_timeout(REQUEST_TIMEOUT),
            Err(LspError::Protocol(_))
        ));
    }
}
