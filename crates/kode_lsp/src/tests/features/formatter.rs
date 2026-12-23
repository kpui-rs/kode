// @author kongweiguang
#![cfg(test)]

use kode_core::services::{DocumentId, WorkspaceTrust};
use serde_json::json;

use crate::{
    CancellationToken, ExternalFormatterDescriptor, FormatterPipeline, LspError, LspFeatureClient,
    PositionEncodingKind,
};

use super::harness::{
    REQUEST_TIMEOUT, assert_quiet, expect_notification, expect_request, open_document,
    reply_result, stamp, start,
};

const URI: &str = "file:///workspace/formatter.rs";

/// Creates one ASCII formatter response that is valid for the captured document source.
fn formatting_result(start: u64, end: u64, replacement: &str) -> serde_json::Value {
    json!([{
        "range":{"start":{"line":0,"character":start},"end":{"line":0,"character":end}},
        "newText":replacement
    }])
}

/// Drops a formatting response that arrives after an edit advances its captured stamp.
#[test]
fn late_formatting_response_is_dropped_after_revision_advance() {
    let fake = start(PositionEncodingKind::Utf16);
    let document_id = DocumentId::new(970);
    let original = "fn main() {}\n";
    open_document(&fake, document_id, 1, URI, original);
    let client = LspFeatureClient::new(fake.session.clone(), REQUEST_TIMEOUT);
    let pipeline = FormatterPipeline::new(client, WorkspaceTrust::Trusted);
    let old_document = fake
        .workspace
        .snapshot(document_id)
        .unwrap_or_else(|error| panic!("formatter snapshot failed: {error:?}"));
    let mut pending = pipeline
        .formatting(&old_document, 4, true, CancellationToken::default())
        .unwrap_or_else(|error| panic!("formatting request failed: {error:?}"));
    let wire = expect_request(&fake.peer, "textDocument/formatting");
    assert_eq!(
        wire.params
            .as_ref()
            .and_then(|value| value.pointer("/options/tabSize"))
            .and_then(serde_json::Value::as_u64),
        Some(4)
    );

    let new_stamp = stamp(&fake.session, document_id, 2);
    let edited_text = "fn main() { /* user edit */ }\n";
    assert!(
        fake.workspace
            .did_change_full(new_stamp, edited_text)
            .unwrap_or_else(|error| panic!("concurrent edit failed: {error:?}"))
            .is_eligible()
    );
    expect_notification(&fake.peer, "textDocument/didChange");

    reply_result(&fake.peer, &wire, formatting_result(10, 12, "late"));
    assert!(matches!(
        pending.recv_timeout(REQUEST_TIMEOUT),
        Err(LspError::StaleResponseDropped)
    ));
}

/// Rejects an already decoded formatter edit if the document changes before application.
#[test]
fn apply_if_current_rejects_a_result_after_a_newer_edit() {
    let fake = start(PositionEncodingKind::Utf16);
    let document_id = DocumentId::new(971);
    let original = "fn main() {}\n";
    let first_stamp = open_document(&fake, document_id, 1, URI, original);
    let pipeline = FormatterPipeline::new(
        LspFeatureClient::new(fake.session.clone(), REQUEST_TIMEOUT),
        WorkspaceTrust::Trusted,
    );
    let document = fake
        .workspace
        .snapshot(document_id)
        .unwrap_or_else(|error| panic!("formatter snapshot failed: {error:?}"));
    let mut pending = pipeline
        .formatting(&document, 4, true, CancellationToken::default())
        .unwrap_or_else(|error| panic!("formatting request failed: {error:?}"));
    let wire = expect_request(&fake.peer, "textDocument/formatting");
    reply_result(&fake.peer, &wire, formatting_result(10, 12, "  "));
    let formatted = pending
        .recv_timeout(REQUEST_TIMEOUT)
        .unwrap_or_else(|error| panic!("formatting response failed: {error:?}"));
    assert_eq!(formatted.stamp(), first_stamp);

    let second_stamp = stamp(&fake.session, document_id, 2);
    let edited_text = "fn main() { user(); }\n";
    fake.workspace
        .did_change_full(second_stamp, edited_text)
        .unwrap_or_else(|error| panic!("newer edit failed: {error:?}"));
    expect_notification(&fake.peer, "textDocument/didChange");
    assert!(matches!(
        pipeline.apply_if_current(&formatted, second_stamp, edited_text),
        Err(LspError::StaleResponseDropped)
    ));
}

/// Blocks external formatter authorization until the workspace is explicitly trusted.
#[test]
fn untrusted_workspace_cannot_authorize_an_external_formatter() {
    let fake = start(PositionEncodingKind::Utf16);
    let pipeline = FormatterPipeline::new(
        LspFeatureClient::new(fake.session, REQUEST_TIMEOUT),
        WorkspaceTrust::Untrusted,
    )
    .with_external_formatter(ExternalFormatterDescriptor::new(
        "rustfmt",
        vec!["--edition".into(), "2024".into()],
    ));
    assert!(matches!(
        pipeline.authorize_external_formatter(),
        Err(LspError::WorkspaceTrustRequired)
    ));
    assert_quiet(&fake.peer);
}
