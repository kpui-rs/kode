// @author kongweiguang
#![cfg(test)]

//! Mock protocol round-trip tests for DD-04 session capabilities, diagnostics, and requests.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use kode_core::services::{CancellationToken, DocumentId};
use serde_json::json;

use crate::{
    ChannelPeer, ChannelTransport, DiagnosticsStore, JsonRpcMessage, JsonRpcResponse,
    LspFeatureClient, LspSession, LspWorkspaceSync, PrepareRenameResult, TextDocumentSyncKind,
    Utf8Position,
};

const URI: &str = "file:///workspace/demo.rs";
const SOURCE: &str = "fn greet(name: &str) {}\n";
const TIMEOUT: Duration = Duration::from_secs(2);

fn start_with_caps() -> (Arc<LspSession>, LspWorkspaceSync, ChannelPeer) {
    let (transport, peer) = ChannelTransport::pair();
    let session = Arc::new(
        LspSession::new(Arc::new(transport)).unwrap_or_else(|e| panic!("session failed: {e:?}")),
    );
    let mut init = session
        .initialize_workspace(Some("file:///workspace"), TIMEOUT, CancellationToken::default())
        .unwrap_or_else(|e| panic!("init failed: {e:?}"));
    let JsonRpcMessage::Request(req) = peer
        .receive(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("init request timeout"))
    else {
        panic!("expected initialize request");
    };
    assert_eq!(
        req.params
            .as_ref()
            .and_then(|p| p.pointer("/capabilities/textDocument/rename/prepareSupport"))
            .and_then(serde_json::Value::as_bool),
        Some(true)
    );
    peer.send(&JsonRpcMessage::Response(JsonRpcResponse {
        id: req.id,
        result: Some(json!({
            "capabilities": {
                "positionEncoding": "utf-16",
                "textDocumentSync": 2,
                "completionProvider": { "triggerCharacters": [".", ":"], "resolveProvider": true },
                "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
                "renameProvider": { "prepareProvider": true },
                "typeDefinitionProvider": true,
                "executeCommandProvider": { "commands": ["demo.organize"] }
            }
        })),
        error: None,
    }))
    .unwrap_or_else(|e| panic!("{e:?}"));
    let resp = init.recv_timeout(TIMEOUT).unwrap_or_else(|e| panic!("{e:?}"));
    session
        .accept_initialize_response(&resp.response)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let _ = peer.receive(TIMEOUT).unwrap_or_else(|e| panic!("{e:?}"));
    let ws = LspWorkspaceSync::new(Arc::clone(&session));
    (session, ws, peer)
}

fn reply(peer: &ChannelPeer, expected_method: &str, result: serde_json::Value) {
    let JsonRpcMessage::Request(req) = peer
        .receive(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("request timeout for {expected_method}"))
    else {
        panic!("expected request {expected_method}");
    };
    assert_eq!(req.method, expected_method);
    peer.send(&JsonRpcMessage::Response(JsonRpcResponse {
        id: req.id,
        result: Some(result),
        error: None,
    }))
    .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn dd04_session_retains_capabilities_and_dispatches_unversioned_diagnostics() {
    let (session, ws, peer) = start_with_caps();
    assert_eq!(session.sync_kind(), TextDocumentSyncKind::Incremental);
    assert_eq!(session.completion_triggers(), vec!['.', ':']);
    assert_eq!(session.signature_triggers(), vec!['(', ',']);
    assert!(session.supports_prepare_rename());
    assert!(session.supports_type_definition());
    assert!(session.supports_execute_command());
    assert_eq!(session.execute_commands(), vec!["demo.organize"]);

    let doc_id = DocumentId::new(410);
    let stamp = session.analysis_stamp(doc_id, 3, 1, 1, 1);
    ws.did_open(stamp, URI, "rust", SOURCE)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let _ = peer.receive(TIMEOUT).unwrap_or_else(|e| panic!("{e:?}"));

    peer.send(&JsonRpcMessage::notification(
        "textDocument/publishDiagnostics",
        Some(json!({
            "uri": URI,
            "diagnostics": [{
                "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 8 } },
                "severity": 2,
                "message": "from gopls"
            }]
        })),
    ))
    .unwrap_or_else(|e| panic!("{e:?}"));

    let store = DiagnosticsStore::default();
    let mut published = 0_usize;
    for _ in 0..100 {
        published += ws.drain_diagnostics(&store).unwrap_or_else(|e| panic!("{e:?}"));
        if published > 0 {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(published, 1);
    let snap = store.snapshot(doc_id, stamp).unwrap_or_else(|| panic!("missing diag"));
    assert_eq!(snap.0, 3);
    assert_eq!(snap.1[0].message(), "from gopls");
}

fn open_demo_snapshot(
    session: &Arc<LspSession>,
    ws: &LspWorkspaceSync,
    peer: &ChannelPeer,
    doc_id: u64,
) -> (crate::AnalysisStamp, crate::LspDocumentSnapshot) {
    let doc = DocumentId::new(doc_id);
    let stamp = session.analysis_stamp(doc, 1, 1, 1, 1);
    ws.did_open(stamp, URI, "rust", SOURCE)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let _ = peer.receive(TIMEOUT).unwrap_or_else(|e| panic!("{e:?}"));
    let snapshot = ws.snapshot(doc).unwrap_or_else(|e| panic!("{e:?}"));
    (stamp, snapshot)
}

#[test]
fn dd04_feature_client_round_trips_completion_list_and_resolve() {
    let (session, ws, peer) = start_with_caps();
    let (stamp, snapshot) = open_demo_snapshot(&session, &ws, &peer, 411);
    let client = LspFeatureClient::new(Arc::clone(&session), TIMEOUT);

    let mut list_req = client
        .completion_list(&snapshot, Utf8Position::new(0, 3), CancellationToken::default())
        .unwrap_or_else(|e| panic!("{e:?}"));
    reply(
        &peer,
        "textDocument/completion",
        json!({
            "isIncomplete": true,
            "items": [{ "label": "greet", "insertTextFormat": 2, "insertText": "greet(${1:name})" }]
        }),
    );
    let list = list_req
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_value_for(stamp)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(list.is_incomplete());
    assert!(list.items()[0].is_snippet());

    let mut resolve_req = client
        .completion_item_resolve(&snapshot, &list.items()[0], CancellationToken::default())
        .unwrap_or_else(|e| panic!("{e:?}"));
    reply(
        &peer,
        "completionItem/resolve",
        json!({
            "label": "greet",
            "detail": "fn greet(name: &str)",
            "documentation": { "kind": "markdown", "value": "Greets a user." },
            "additionalTextEdits": [{
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                "newText": "// auto\n"
            }]
        }),
    );
    let resolved = resolve_req
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_value_for(stamp)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(resolved.detail(), Some("fn greet(name: &str)"));
    assert_eq!(resolved.additional_text_edits().len(), 1);
    assert_eq!(resolved.documentation().map(|d| d.value()), Some("Greets a user."));
}

#[test]
fn dd04_feature_client_round_trips_type_def_prepare_rename_exec_and_sig_help() {
    let (session, ws, peer) = start_with_caps();
    let (stamp, snapshot) = open_demo_snapshot(&session, &ws, &peer, 412);
    let client = LspFeatureClient::new(Arc::clone(&session), TIMEOUT);

    let mut td_req = client
        .type_definition(&snapshot, Utf8Position::new(0, 9), CancellationToken::default())
        .unwrap_or_else(|e| panic!("{e:?}"));
    reply(
        &peer,
        "textDocument/typeDefinition",
        json!([{
            "uri": URI,
            "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 8 } }
        }]),
    );
    let td = td_req
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_value_for(stamp)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(td.len(), 1);
    assert_eq!(td[0].target_uri(), URI);

    let mut pr_req = client
        .prepare_rename(&snapshot, Utf8Position::new(0, 4), CancellationToken::default())
        .unwrap_or_else(|e| panic!("{e:?}"));
    reply(
        &peer,
        "textDocument/prepareRename",
        json!({
            "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 8 } },
            "placeholder": "greet"
        }),
    );
    let pr = pr_req
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_value_for(stamp)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(matches!(
        pr,
        Some(PrepareRenameResult::Range { placeholder: Some(ref p), .. }) if p == "greet"
    ));

    let mut ec_req = client
        .execute_command(&snapshot, "demo.organize", vec![json!(URI)], CancellationToken::default())
        .unwrap_or_else(|e| panic!("{e:?}"));
    reply(&peer, "workspace/executeCommand", json!({ "applied": true }));
    let ec = ec_req
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_value_for(stamp)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(ec.get("applied").and_then(serde_json::Value::as_bool), Some(true));

    let mut sh_req = client
        .signature_help(&snapshot, Utf8Position::new(0, 9), CancellationToken::default())
        .unwrap_or_else(|e| panic!("{e:?}"));
    reply(
        &peer,
        "textDocument/signatureHelp",
        json!({
            "activeSignature": 0,
            "signatures": [{
                "label": "fn greet(name: &str)",
                "documentation": { "kind": "markdown", "value": "Prints a greeting" },
                "activeParameter": 0,
                "parameters": [{ "label": [9, 19], "documentation": "Person to greet" }]
            }]
        }),
    );
    let sh = sh_req
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_value_for(stamp)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(sh.signatures, vec!["fn greet(name: &str)"]);
    assert_eq!(sh.signature_details[0].parameters[0].label, "name: &str");
    assert_eq!(
        sh.signature_details[0].parameters[0].documentation.as_ref().map(|d| d.value()),
        Some("Person to greet")
    );
}

#[test]
fn dd04_lsp_request_cancel_does_not_race_with_dispatcher_sweep() {
    let (session, _ws, peer) = start_with_caps();
    // Continuously issue and immediately cancel requests while the dispatcher actively sweeps.
    // Prior to making cancel_pending remove before setting the token, sweep_pending could steal
    // the entry and cause cancel() to return false intermittently.
    for _ in 0..100 {
        let mut req = session
            .request("workspace/symbol", Some(json!({"query": "x"})), None, TIMEOUT)
            .unwrap_or_else(|e| panic!("request failed: {e:?}"));
        assert!(req.cancel(), "direct cancel() must win atomically over sweep_pending");
        assert!(!req.cancel(), "second cancel() must return false");
        assert_eq!(req.recv_timeout(TIMEOUT), Err(crate::LspError::Cancelled));
        while peer.receive(Duration::ZERO).ok().flatten().is_some() {}
    }
}
