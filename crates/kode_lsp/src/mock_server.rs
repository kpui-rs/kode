// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic in-process mock LSP server over [`ChannelTransport`] for full E2E testing.
//!
//! Serves all core Language Server Protocol capabilities without spawning `rust-analyzer` or
//! any external process, and supports deterministic crash simulation for restart backoff tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

use crate::protocol::{JsonRpcMessage, JsonRpcNotification, JsonRpcResponse};
use crate::transport::{ChannelPeer, ChannelTransport};

/// Handle to a running background mock LSP server paired with a [`ChannelTransport`].
pub struct MockLspServer {
    stop: Arc<AtomicBool>,
    crash: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for MockLspServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MockLspServer")
            .field("running", &self.handle.is_some())
            .finish()
    }
}

impl MockLspServer {
    /// Starts the mock server thread and returns `(client_transport, server_handle)`.
    #[must_use]
    pub fn start() -> (Arc<ChannelTransport>, Self) {
        let (transport, peer) = ChannelTransport::pair();
        let stop = Arc::new(AtomicBool::new(false));
        let crash = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let crash_bg = Arc::clone(&crash);
        let handle = thread::Builder::new()
            .name("kode-mock-lsp".to_owned())
            .spawn(move || run_mock_loop(peer, stop_bg, crash_bg))
            .ok();
        (
            Arc::new(transport),
            Self {
                stop,
                crash,
                handle,
            },
        )
    }

    /// Closes the server output immediately to simulate an unexpected LSP process crash.
    pub fn simulate_crash(&self) {
        self.crash.store(true, Ordering::Release);
    }

    /// Requests graceful loop termination and joins the background server thread.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MockLspServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_mock_loop(mut peer: ChannelPeer, stop: Arc<AtomicBool>, crash: Arc<AtomicBool>) {
    let mut last_uri = String::new();
    let mut last_version = 0_u64;
    while !stop.load(Ordering::Acquire) {
        if crash.load(Ordering::Acquire) {
            peer.close_server_output();
            return;
        }
        match peer.receive(Duration::from_millis(20)) {
            Ok(Some(JsonRpcMessage::Request(req))) => {
                let is_shutdown = req.method == "shutdown";
                let params = req.params.unwrap_or(Value::Null);
                let result = handle_request(&req.method, &params, &last_uri);
                let _ = peer.send(&JsonRpcMessage::Response(JsonRpcResponse {
                    id: req.id,
                    result: Some(result),
                    error: None,
                }));
                if is_shutdown {
                    continue;
                }
            }
            Ok(Some(JsonRpcMessage::Notification(notif))) => match notif.method.as_str() {
                "exit" => return,
                "textDocument/didOpen" => {
                    if let Some(doc) = notif.params.as_ref().and_then(|p| p.get("textDocument")) {
                        last_uri = doc
                            .get("uri")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        last_version = doc.get("version").and_then(Value::as_u64).unwrap_or(1);
                        publish_sample_diagnostics(&peer, &last_uri, last_version);
                    }
                }
                "textDocument/didChange" => {
                    if let Some(doc) = notif.params.as_ref().and_then(|p| p.get("textDocument")) {
                        if let Some(uri) = doc.get("uri").and_then(Value::as_str) {
                            last_uri = uri.to_owned();
                        }
                        last_version = doc
                            .get("version")
                            .and_then(Value::as_u64)
                            .unwrap_or(last_version.saturating_add(1));
                        publish_sample_diagnostics(&peer, &last_uri, last_version);
                    }
                }
                _ => {}
            },
            Ok(Some(JsonRpcMessage::Response(_))) | Ok(None) => {}
            Err(_) => return,
        }
    }
}

fn publish_sample_diagnostics(peer: &ChannelPeer, uri: &str, version: u64) {
    if uri.is_empty() {
        return;
    }
    let _ = peer.send(&JsonRpcMessage::Notification(JsonRpcNotification {
        method: "textDocument/publishDiagnostics".to_owned(),
        params: Some(json!({
            "uri": uri,
            "version": version,
            "diagnostics": [{
                "range": {
                    "start": { "line": 0, "character": 4 },
                    "end": { "line": 0, "character": 11 }
                },
                "severity": 2,
                "code": "mock_warn",
                "source": "mock-lsp",
                "message": "sample diagnostic warning"
            }]
        })),
    }));
}

fn handle_request(method: &str, params: &Value, active_uri: &str) -> Value {
    let uri = params
        .get("textDocument")
        .and_then(|d| d.get("uri"))
        .and_then(Value::as_str)
        .unwrap_or(active_uri);
    match method {
        "initialize" => initialize_result(),
        "shutdown" => Value::Null,
        "textDocument/completion" => completion_result(),
        "textDocument/hover" => json!({
            "contents": {
                "kind": "markdown",
                "value": "```rust\npub fn greet(name: &str) -> String\n```\nFormats a greeting."
            }
        }),
        "textDocument/signatureHelp" => json!({
            "signatures": [
                { "label": "fn greet(name: &str, loud: bool) -> String" },
                { "label": "fn greet_default(name: &str) -> String" }
            ],
            "activeSignature": 0,
            "activeParameter": 1
        }),
        "textDocument/definition"
        | "textDocument/implementation"
        | "textDocument/typeDefinition" => json!([{
            "uri": uri,
            "range": { "start": { "line": 2, "character": 7 }, "end": { "line": 2, "character": 12 } }
        }]),
        "textDocument/references" => json!([
            { "uri": uri, "range": { "start": { "line": 2, "character": 7 }, "end": { "line": 2, "character": 12 } } },
            { "uri": "file:///workspace/src/caller.rs", "range": { "start": { "line": 5, "character": 4 }, "end": { "line": 5, "character": 9 } } }
        ]),
        "textDocument/prepareRename" => json!({
            "start": { "line": 2, "character": 7 },
            "end": { "line": 2, "character": 12 }
        }),
        "textDocument/rename" => rename_result(params, uri),
        "textDocument/codeAction" => json!([{
            "title": "Prefix unused variable with underscore",
            "kind": "quickfix",
            "edit": {
                "changes": {
                    uri: [{
                        "range": { "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 11 } },
                        "newText": "_unused"
                    }]
                }
            }
        }]),
        "textDocument/formatting" => json!([{
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } },
            "newText": "f"
        }]),
        "textDocument/inlayHint" => json!([
            { "position": { "line": 1, "character": 10 }, "label": ": &str", "kind": 1, "paddingLeft": false },
            { "position": { "line": 4, "character": 10 }, "label": "name: ", "kind": 2, "paddingRight": true }
        ]),
        "textDocument/documentSymbol" => json!([{
            "name": "Greeter",
            "kind": 23,
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 6, "character": 1 } },
            "selectionRange": { "start": { "line": 0, "character": 7 }, "end": { "line": 0, "character": 14 } },
            "children": [{
                "name": "greet",
                "kind": 6,
                "range": { "start": { "line": 2, "character": 4 }, "end": { "line": 5, "character": 5 } },
                "selectionRange": { "start": { "line": 2, "character": 7 }, "end": { "line": 2, "character": 12 } }
            }]
        }]),
        "textDocument/semanticTokens/full" => json!({ "data": [0, 0, 2, 0, 0] }),
        "textDocument/foldingRange" => json!([{ "startLine": 0, "endLine": 6 }]),
        _ => Value::Null,
    }
}

fn rename_result(params: &Value, uri: &str) -> Value {
    let new_name = params
        .get("newName")
        .and_then(Value::as_str)
        .unwrap_or("renamed");
    json!({
        "changes": {
            uri: [{
                "range": { "start": { "line": 2, "character": 7 }, "end": { "line": 2, "character": 12 } },
                "newText": new_name
            }],
            "file:///workspace/src/caller.rs": [{
                "range": { "start": { "line": 5, "character": 4 }, "end": { "line": 5, "character": 9 } },
                "newText": new_name
            }]
        }
    })
}

fn initialize_result() -> Value {
    json!({
        "capabilities": {
            "positionEncoding": "utf-16",
            "textDocumentSync": { "openClose": true, "change": 2, "save": true },
            "completionProvider": { "triggerCharacters": [".", ":"] },
            "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
            "hoverProvider": true,
            "definitionProvider": true,
            "typeDefinitionProvider": true,
            "implementationProvider": true,
            "referencesProvider": true,
            "renameProvider": { "prepareProvider": true },
            "codeActionProvider": true,
            "documentFormattingProvider": true,
            "documentSymbolProvider": true,
            "inlayHintProvider": true,
            "foldingRangeProvider": true,
            "semanticTokensProvider": { "full": true, "legend": { "tokenTypes": ["keyword"], "tokenModifiers": [] } }
        }
    })
}

fn completion_result() -> Value {
    json!({
        "isIncomplete": false,
        "items": [
            {
                "label": "greet_loud",
                "kind": 3,
                "detail": "fn(name: &str) -> String",
                "insertText": "greet_loud(${1:name})$0",
                "textEdit": {
                    "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 2 } },
                    "newText": "greet_loud(${1:name})$0"
                },
                "additionalTextEdits": []
            },
            {
                "label": "greet",
                "kind": 3,
                "detail": "fn(name: &str) -> String",
                "insertText": "greet(${1:name})$0",
                "textEdit": {
                    "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 2 } },
                    "newText": "greet(${1:name})$0"
                },
                "additionalTextEdits": []
            }
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::completion_tx::decode_completion_edit_items;
    use crate::document_symbols::decode_document_symbols;
    use crate::inlay_hints::decode_inlay_hints;
    use crate::position::{PositionCodec, PositionEncodingKind};

    #[test]
    fn mock_server_handlers_return_valid_decodable_lsp_payloads() {
        let caps = initialize_result();
        let summary = crate::hub::parse_capabilities_summary(
            caps.get("capabilities").unwrap_or(&Value::Null),
        );
        assert!(summary.supports_hover);
        assert!(summary.supports_definition);
        assert!(summary.supports_references);
        assert!(summary.supports_inlay_hints);
        assert!(summary.supports_document_symbol);
        assert!(summary.supports_document_formatting);
        assert!(summary.supports_code_action);
        assert!(summary.supports_rename_prepare);

        let items = decode_completion_edit_items(
            &handle_request("textDocument/completion", &json!({}), "file:///a.rs"),
            "gr\n",
            PositionCodec::new(PositionEncodingKind::Utf16),
        )
        .unwrap_or_default();
        assert_eq!(items.len(), 2);

        let hints = decode_inlay_hints(&handle_request(
            "textDocument/inlayHint",
            &json!({}),
            "file:///a.rs",
        ))
        .unwrap_or_default();
        assert_eq!(hints.len(), 2);

        let syms = decode_document_symbols(&handle_request(
            "textDocument/documentSymbol",
            &json!({}),
            "file:///a.rs",
        ))
        .unwrap_or_default();
        assert_eq!(syms[0].name, "Greeter");
        assert_eq!(syms[0].children[0].name, "greet");

        let rename = handle_request(
            "textDocument/rename",
            &json!({ "newName": "salute" }),
            "file:///a.rs",
        );
        assert_eq!(rename["changes"].as_object().map(serde_json::Map::len), Some(2));
    }
}
