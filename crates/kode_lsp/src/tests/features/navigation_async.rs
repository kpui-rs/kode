// @author kongweiguang
#![cfg(test)]

//! Mock-server coverage for independent navigation requests and cancellation.

use kode_core::services::{CancellationToken, DocumentId};
use serde_json::json;

use crate::{CancelRequestParams, LspError, LspFeatureClient, PositionEncodingKind, Utf8Position};

use super::harness::{
    REQUEST_TIMEOUT, expect_notification, expect_request, open_document, reply_result, start,
};

/// Resolves an unopened local target using negotiated UTF-16 positions and percent-encoded paths.
#[test]
fn navigation_decodes_unopened_file_target_with_unicode() {
    let fake = start(PositionEncodingKind::Utf16);
    let id = DocumentId::new(1011);
    let origin = "file:///workspace/origin.rs";
    let stamp = open_document(&fake, id, 1, origin, "fn main() {}\n");
    let doc = fake
        .workspace
        .snapshot(id)
        .unwrap_or_else(|e| panic!("snapshot: {e:?}"));
    let dir = std::env::temp_dir().join(format!("kode lsp target {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let path = dir.join("unopened.rs");
    std::fs::write(&path, "😀 foo\n").unwrap_or_else(|e| panic!("write: {e}"));
    let uri = crate::path_to_canonical_uri(&path).replace(' ', "%20");
    let client = LspFeatureClient::new(fake.session.clone(), REQUEST_TIMEOUT);
    let mut request = client
        .definition(&doc, Utf8Position::new(0, 3), CancellationToken::default())
        .unwrap_or_else(|e| panic!("definition: {e:?}"));
    let sent = expect_request(&fake.peer, "textDocument/definition");
    reply_result(
        &fake.peer,
        &sent,
        json!({"uri":uri,"range":{"start":{"line":0,"character":3},"end":{"line":0,"character":6}}}),
    );
    let result = request
        .recv_timeout(REQUEST_TIMEOUT)
        .and_then(|v| v.into_value_for(stamp))
        .unwrap_or_else(|e| panic!("target: {e:?}"));
    assert_eq!(result[0].target_selection_range().start().character(), 5);
    assert_eq!(result[0].target_selection_range().end().character(), 8);
    let _ = std::fs::remove_dir_all(dir);
}

/// Ensures implementation uses its own LSP method and survives hover cancellation and a late reply.
#[test]
fn implementation_and_hover_are_independent_when_cancel_is_ignored() {
    let fake = start(PositionEncodingKind::Utf16);
    let id = DocumentId::new(1010);
    let uri = "file:///workspace/independent.rs";
    let stamp = open_document(&fake, id, 1, uri, "😀 name\nname");
    let doc = fake
        .workspace
        .snapshot(id)
        .unwrap_or_else(|e| panic!("snapshot: {e:?}"));
    let client = LspFeatureClient::new(fake.session.clone(), REQUEST_TIMEOUT);
    let pos = Utf8Position::new(0, 5);
    let mut old_hover = client
        .hover(&doc, pos, CancellationToken::default())
        .unwrap_or_else(|e| panic!("hover: {e:?}"));
    let old_request = expect_request(&fake.peer, "textDocument/hover");
    let mut implementation = client
        .implementation(&doc, pos, CancellationToken::default())
        .unwrap_or_else(|e| panic!("implementation: {e:?}"));
    let nav_request = expect_request(&fake.peer, "textDocument/implementation");
    assert_eq!(
        nav_request
            .params
            .as_ref()
            .and_then(|v| v.pointer("/position/character"))
            .and_then(|v| v.as_u64()),
        Some(3)
    );
    assert!(old_hover.cancel());
    let cancelled = expect_notification(&fake.peer, "$/cancelRequest");
    let cancelled_id = cancelled
        .params
        .as_ref()
        .and_then(|v| CancelRequestParams::from_value(v).ok())
        .map(|p| p.id);
    assert_eq!(cancelled_id, old_request.id.request_id());
    let mut new_hover = client
        .hover(&doc, pos, CancellationToken::default())
        .unwrap_or_else(|e| panic!("new hover: {e:?}"));
    let new_request = expect_request(&fake.peer, "textDocument/hover");
    reply_result(
        &fake.peer,
        &new_request,
        json!({"contents":"new documentation"}),
    );
    reply_result(
        &fake.peer,
        &nav_request,
        json!({"uri":uri,"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":4}}}),
    );
    reply_result(
        &fake.peer,
        &old_request,
        json!({"contents":"stale documentation"}),
    );
    let new_value = new_hover
        .recv_timeout(REQUEST_TIMEOUT)
        .and_then(|v| v.into_value_for(stamp))
        .unwrap_or_else(|e| panic!("new hover response: {e:?}"));
    assert_eq!(new_value.contents()[0].value(), "new documentation");
    let locations = implementation
        .recv_timeout(REQUEST_TIMEOUT)
        .and_then(|v| v.into_value_for(stamp))
        .unwrap_or_else(|e| panic!("implementation response: {e:?}"));
    assert_eq!(locations.len(), 1);
    assert_eq!(locations[0].target_selection_range().start().line(), 1);
    assert!(matches!(
        old_hover.recv_timeout(REQUEST_TIMEOUT),
        Err(LspError::Cancelled)
    ));
}
