// @author kongweiguang
#![cfg(test)]

use kode_core::services::{CancellationToken, DocumentId};
use serde_json::{Value, json};

use crate::{
    JsonRpcRequest, LspDocumentSnapshot, LspFeatureClient, MAX_SYNC_BYTES, MAX_SYNC_LINES,
    PositionEncodingKind, TextEdit, Utf8Position, Utf8Range,
};

use super::harness::{
    FakeLsp, REQUEST_TIMEOUT, assert_quiet, expect_notification, expect_request, open_document,
    reply_result, stamp, start,
};

const URI: &str = "file:///workspace/emoji.rs";
const SOURCE: &str = "😀 foo\nfoo";

/// Builds one JSON LSP range using negotiated wire columns.
fn wire_range(line: u64, start: u64, end: u64) -> Value {
    json!({
        "start":{"line":line,"character":start},
        "end":{"line":line,"character":end}
    })
}

/// Receives a positional request and checks its method and encoded cursor column.
fn positioned_request(
    peer: &crate::ChannelPeer,
    method: &str,
    expected_column: u64,
) -> JsonRpcRequest {
    let request = expect_request(peer, method);
    assert_eq!(
        request
            .params
            .as_ref()
            .and_then(|value| value.pointer("/position/line"))
            .and_then(Value::as_u64),
        Some(0)
    );
    assert_eq!(
        request
            .params
            .as_ref()
            .and_then(|value| value.pointer("/position/character"))
            .and_then(Value::as_u64),
        Some(expected_column)
    );
    request
}

/// Verifies completion request encoding and response edit conversion around an emoji.
fn completion_round_trip(
    fake: &FakeLsp,
    client: &LspFeatureClient,
    document: &LspDocumentSnapshot,
    active_stamp: crate::AnalysisStamp,
    encoded_column: u64,
) {
    let mut completion = client
        .completion(
            document,
            Utf8Position::new(0, 5),
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("completion start failed: {error:?}"));
    let request = positioned_request(&fake.peer, "textDocument/completion", encoded_column);
    reply_result(
        &fake.peer,
        &request,
        json!([{
            "label":"foo-completion",
            "kind":3,
            "textEdit":{"range":wire_range(0, encoded_column, encoded_column + 3),"newText":"foo"}
        }]),
    );
    let result = completion
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("completion response failed: {error:?}"));
    let items = result
        .value_for(active_stamp)
        .unwrap_or_else(|error| panic!("completion result went stale: {error:?}"));
    assert_eq!(items[0].label(), "foo-completion");
    assert_eq!(
        items[0]
            .text_edit()
            .and_then(|edit| edit.range())
            .map(|range| range.start().character()),
        Some(5)
    );
}

/// Verifies hover request encoding and response range conversion around an emoji.
fn hover_round_trip(
    fake: &FakeLsp,
    client: &LspFeatureClient,
    document: &LspDocumentSnapshot,
    active_stamp: crate::AnalysisStamp,
    encoded_column: u64,
) {
    let mut hover = client
        .hover(
            document,
            Utf8Position::new(0, 5),
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("hover start failed: {error:?}"));
    let request = positioned_request(&fake.peer, "textDocument/hover", encoded_column);
    reply_result(
        &fake.peer,
        &request,
        json!({
            "contents":{"kind":"markdown","value":"**foo**"},
            "range":wire_range(0, encoded_column, encoded_column + 3)
        }),
    );
    let result = hover
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("hover response failed: {error:?}"));
    let value = result
        .value_for(active_stamp)
        .unwrap_or_else(|error| panic!("hover result went stale: {error:?}"));
    assert_eq!(value.contents()[0].value(), "**foo**");
    assert_eq!(
        value.range().map(|range| range.start().character()),
        Some(5)
    );
}

/// Verifies definition and references decode their ranges against the active source snapshots.
fn navigation_round_trip(
    fake: &FakeLsp,
    client: &LspFeatureClient,
    document: &LspDocumentSnapshot,
    active_stamp: crate::AnalysisStamp,
    encoded_column: u64,
) {
    let mut definition = client
        .definition(
            document,
            Utf8Position::new(0, 5),
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("definition start failed: {error:?}"));
    let request = positioned_request(&fake.peer, "textDocument/definition", encoded_column);
    reply_result(
        &fake.peer,
        &request,
        json!([{
            "originSelectionRange":wire_range(0, encoded_column, encoded_column + 3),
            "targetUri":URI,
            "targetRange":wire_range(1, 0, 3),
            "targetSelectionRange":wire_range(1, 0, 3)
        }]),
    );
    let result = definition
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("definition response failed: {error:?}"));
    let locations = result
        .value_for(active_stamp)
        .unwrap_or_else(|error| panic!("definition result went stale: {error:?}"));
    assert_eq!(locations[0].target_uri(), URI);
    assert_eq!(
        locations[0]
            .origin_selection_range()
            .map(|range| range.start().character()),
        Some(5)
    );
    assert_eq!(locations[0].target_selection_range().start().line(), 1);

    let mut references = client
        .references(
            document,
            Utf8Position::new(0, 5),
            true,
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("references start failed: {error:?}"));
    let request = positioned_request(&fake.peer, "textDocument/references", encoded_column);
    assert_eq!(
        request
            .params
            .as_ref()
            .and_then(|value| value.pointer("/context/includeDeclaration"))
            .and_then(Value::as_bool),
        Some(true)
    );
    reply_result(
        &fake.peer,
        &request,
        json!([
            {"uri":URI,"range":wire_range(0, encoded_column, encoded_column + 3)},
            {"uri":URI,"range":wire_range(1, 0, 3)}
        ]),
    );
    let result = references
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("references response failed: {error:?}"));
    let locations = result
        .value_for(active_stamp)
        .unwrap_or_else(|error| panic!("references result went stale: {error:?}"));
    assert_eq!(locations.len(), 2);
    assert_eq!(locations[0].target_selection_range().start().character(), 5);
    assert_eq!(locations[1].target_selection_range().start().line(), 1);
}

/// Verifies rename and code-action workspace edits use negotiated emoji-aware coordinates.
fn edit_round_trip(
    fake: &FakeLsp,
    client: &LspFeatureClient,
    document: &LspDocumentSnapshot,
    active_stamp: crate::AnalysisStamp,
    encoded_column: u64,
) {
    let mut rename = client
        .rename(
            document,
            Utf8Position::new(0, 5),
            "renamed",
            CancellationToken::default(),
        )
        .unwrap_or_else(|error| panic!("rename start failed: {error:?}"));
    let request = positioned_request(&fake.peer, "textDocument/rename", encoded_column);
    assert_eq!(
        request
            .params
            .as_ref()
            .and_then(|value| value.get("newName"))
            .and_then(Value::as_str),
        Some("renamed")
    );
    reply_result(
        &fake.peer,
        &request,
        json!({"changes":{"file:///workspace/emoji.rs":[{
            "range":wire_range(0, encoded_column, encoded_column + 3),
            "newText":"renamed"
        }]}}),
    );
    let result = rename
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("rename response failed: {error:?}"));
    let workspace_edit = result
        .value_for(active_stamp)
        .unwrap_or_else(|error| panic!("rename result went stale: {error:?}"));
    assert_eq!(
        workspace_edit
            .apply_to_document(URI, document.text())
            .unwrap_or_else(|error| panic!("rename edit failed: {error:?}")),
        Some("😀 renamed\nbar".into())
    );

    let action_range = Utf8Range::new(Utf8Position::new(0, 5), Utf8Position::new(0, 8))
        .unwrap_or_else(|error| panic!("action range failed: {error:?}"));
    let mut actions = client
        .code_actions(document, action_range, CancellationToken::default())
        .unwrap_or_else(|error| panic!("code action start failed: {error:?}"));
    let request = expect_request(&fake.peer, "textDocument/codeAction");
    assert_eq!(
        request
            .params
            .as_ref()
            .and_then(|value| value.pointer("/range/start/character"))
            .and_then(Value::as_u64),
        Some(encoded_column)
    );
    reply_result(
        &fake.peer,
        &request,
        json!([{
            "title":"Replace foo",
            "kind":"quickfix",
            "edit":{"changes":{"file:///workspace/emoji.rs":[{
                "range":wire_range(0, encoded_column, encoded_column + 3),
                "newText":"baz"
            }]}}
        }]),
    );
    let result = actions
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("code action response failed: {error:?}"));
    let actions = result
        .value_for(active_stamp)
        .unwrap_or_else(|error| panic!("code action result went stale: {error:?}"));
    assert_eq!(actions[0].title(), "Replace foo");
    assert_eq!(
        actions[0]
            .edit()
            .and_then(|edit| edit.apply_to_document(URI, document.text()).ok())
            .flatten(),
        Some("😀 baz\nbar".into())
    );
}

/// Exercises initialize, open, change, feature requests, save, and close with UTF-8 and UTF-16.
#[test]
fn lifecycle_and_feature_requests_round_trip_with_emoji_positions() {
    for encoding in [PositionEncodingKind::Utf16, PositionEncodingKind::Utf8] {
        let fake = start(encoding);
        let document_id = DocumentId::new(if encoding == PositionEncodingKind::Utf8 {
            901
        } else {
            900
        });
        open_document(&fake, document_id, 1, URI, SOURCE);
        let changed_stamp = stamp(&fake.session, document_id, 2);
        let edit_range = Utf8Range::new(Utf8Position::new(1, 0), Utf8Position::new(1, 3))
            .unwrap_or_else(|error| panic!("change range failed: {error:?}"));
        assert!(
            fake.workspace
                .did_change_incremental(changed_stamp, &[TextEdit::new(edit_range, "bar")])
                .unwrap_or_else(|error| panic!("didChange failed: {error:?}"))
                .is_eligible()
        );
        let changed = expect_notification(&fake.peer, "textDocument/didChange");
        assert_eq!(
            changed
                .params
                .as_ref()
                .and_then(|value| value.pointer("/contentChanges/0/text"))
                .and_then(Value::as_str),
            Some("bar")
        );
        let document = fake
            .workspace
            .snapshot(document_id)
            .unwrap_or_else(|error| panic!("document snapshot failed: {error:?}"));
        assert_eq!(document.text(), "😀 foo\nbar");
        let encoded_column = match encoding {
            PositionEncodingKind::Utf8 => 5,
            PositionEncodingKind::Utf16 => 3,
            PositionEncodingKind::Utf32 => 2,
        };
        let client = LspFeatureClient::new(fake.session.clone(), REQUEST_TIMEOUT);
        completion_round_trip(&fake, &client, &document, changed_stamp, encoded_column);
        hover_round_trip(&fake, &client, &document, changed_stamp, encoded_column);
        navigation_round_trip(&fake, &client, &document, changed_stamp, encoded_column);
        edit_round_trip(&fake, &client, &document, changed_stamp, encoded_column);
        fake.workspace
            .did_save(changed_stamp, None)
            .unwrap_or_else(|error| panic!("didSave failed: {error:?}"));
        expect_notification(&fake.peer, "textDocument/didSave");
        assert!(
            fake.workspace
                .did_close(changed_stamp)
                .unwrap_or_else(|error| panic!("didClose failed: {error:?}"))
        );
        expect_notification(&fake.peer, "textDocument/didClose");
    }
}

/// Rejects byte- and line-oversized source at open and change boundaries without LSP messages.
#[test]
fn oversized_sources_never_emit_open_or_change() {
    let fake = start(PositionEncodingKind::Utf16);
    let opening_cases = [
        (
            DocumentId::new(920),
            "file:///workspace/oversized-bytes.txt",
            "x".repeat(MAX_SYNC_BYTES + 1),
        ),
        (
            DocumentId::new(921),
            "file:///workspace/oversized-lines.txt",
            "\n".repeat(MAX_SYNC_LINES),
        ),
    ];
    for (document_id, uri, text) in opening_cases {
        let first_stamp = stamp(&fake.session, document_id, 1);
        assert!(
            !fake
                .workspace
                .did_open(first_stamp, uri, "text", text.clone())
                .unwrap_or_else(|error| panic!("oversized didOpen failed: {error:?}"))
                .is_eligible()
        );
        assert_quiet(&fake.peer);
        let next_stamp = stamp(&fake.session, document_id, 2);
        assert!(
            !fake
                .workspace
                .did_change_full(next_stamp, text)
                .unwrap_or_else(|error| panic!("oversized ineligible change failed: {error:?}"))
                .is_eligible()
        );
        assert_quiet(&fake.peer);
    }

    let change_cases = [
        (
            DocumentId::new(930),
            "file:///workspace/change-oversized-bytes.txt",
            "x".repeat(MAX_SYNC_BYTES + 1),
        ),
        (
            DocumentId::new(931),
            "file:///workspace/change-oversized-lines.txt",
            "\n".repeat(MAX_SYNC_LINES),
        ),
    ];
    for (document_id, uri, text) in change_cases {
        let first_stamp = open_document(&fake, document_id, 1, uri, "small");
        let next_stamp = stamp(&fake.session, document_id, 2);
        assert!(
            !fake
                .workspace
                .did_change_full(next_stamp, text)
                .unwrap_or_else(|error| panic!("oversized didChange failed: {error:?}"))
                .is_eligible()
        );
        assert_quiet(&fake.peer);
        assert_ne!(first_stamp, next_stamp);
    }
}
