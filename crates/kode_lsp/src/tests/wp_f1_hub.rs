// @author kongweiguang
#![deny(unsafe_code)]

//! Wave F / WP-F1 tests: strict-order LSP 3.17 lifecycle, UTF-16 codec, URI canonicalization,
//! dual-channel diagnostics merge, request tickets, trust gate, crash backoff, and idle eviction.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kode_core::services::{DocumentId, WorkspaceTrust};
use serde_json::json;

use crate::{
    AnalysisStamp, BUILTIN_SERVERS, CRASH_BACKOFF_MS, ChannelTransport, CrashDecision,
    DID_CHANGE_DEBOUNCE_MS, DID_CHANGE_FULL_FALLBACK_EDITS, DidChangeCoalescer, DiscoveredServer,
    DiscoverySource, HubAcquireOutcome, IDLE_SHUTDOWN_SECS, JsonRpcMessage, JsonRpcNotification,
    JsonRpcRequest, JsonRpcResponse, LspCodec, LspHub, LspLifecycleState, LspPosition, LspRange,
    LspTransport, MergedDiagnostic, PushPullDiagnosticsStore, RequestTicket, RpcId, SyncFlushMode,
    TextDocumentSyncKind, builtin_server_configs, canonicalize_file_uri,
    parse_capabilities_summary, path_to_canonical_uri, servers_for_language,
};

fn method_of(msg: &JsonRpcMessage) -> Option<String> {
    match msg {
        JsonRpcMessage::Request(r) => Some(r.method.clone()),
        JsonRpcMessage::Notification(n) => Some(n.method.clone()),
        JsonRpcMessage::Response(_) => None,
    }
}

fn spawn_mock_lsp_server(
    peer: crate::ChannelPeer,
    expected_len: usize,
) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::Builder::new()
        .name("kode-lsp-mock".to_owned())
        .spawn(move || -> Vec<String> {
            let mut seen = Vec::new();
            for _ in 0..expected_len {
                let msg = peer
                    .receive(Duration::from_secs(2))
                    .unwrap_or_else(|e| panic!("peer recv failed: {e:?}"))
                    .unwrap_or_else(|| panic!("peer recv timed out"));
                if let Some(m) = method_of(&msg) {
                    seen.push(m.clone());
                    if let JsonRpcMessage::Request(req) = msg {
                        let result = mock_response_for(&m);
                        peer.send(&JsonRpcMessage::Response(JsonRpcResponse {
                            id: req.id,
                            result: Some(result),
                            error: None,
                        }))
                        .unwrap_or_else(|e| panic!("peer send failed: {e:?}"));
                    }
                }
            }
            seen
        })
        .unwrap_or_else(|e| panic!("mock thread spawn failed: {e}"))
}

fn mock_response_for(method: &str) -> serde_json::Value {
    match method {
        "initialize" => json!({
            "capabilities": {
                "textDocumentSync": 2,
                "completionProvider": { "triggerCharacters": [".", ":"] },
                "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
                "hoverProvider": true,
                "definitionProvider": true,
                "foldingRangeProvider": true,
                "inlayHintProvider": true,
                "diagnosticProvider": {},
                "renameProvider": { "prepareProvider": true },
                "documentFormattingProvider": true
            }
        }),
        "textDocument/completion" => json!({ "items": [{ "label": "foo" }] }),
        "textDocument/hover" => json!({ "contents": { "kind": "markdown", "value": "fn foo()" } }),
        "textDocument/definition" => json!([]),
        _ => json!(null),
    }
}

#[test]
fn strict_order_lsp_3_17_lifecycle_over_channel_transport() {
    let (client, peer) = ChannelTransport::pair();
    let expected = [
        "initialize",
        "initialized",
        "textDocument/didOpen",
        "textDocument/didChange",
        "textDocument/completion",
        "textDocument/hover",
        "textDocument/definition",
        "textDocument/didSave",
        "textDocument/didClose",
        "shutdown",
        "exit",
    ];
    let server_thread = spawn_mock_lsp_server(peer, expected.len());
    let send_req = |id: u64, method: &str, params: serde_json::Value| {
        client
            .send(&JsonRpcMessage::Request(JsonRpcRequest {
                id: RpcId::Number(id),
                method: method.to_owned(),
                params: Some(params),
            }))
            .unwrap_or_else(|e| panic!("{e:?}"));
        client
            .receive(Duration::from_secs(2))
            .unwrap_or_else(|e| panic!("{e:?}"))
            .unwrap_or_else(|| panic!("client recv timed out"))
    };
    let send_notif = |method: &str, params: serde_json::Value| {
        client
            .send(&JsonRpcMessage::Notification(JsonRpcNotification {
                method: method.to_owned(),
                params: Some(params),
            }))
            .unwrap_or_else(|e| panic!("{e:?}"));
    };
    let init_resp = send_req(1, "initialize", json!({ "capabilities": {} }));
    let JsonRpcMessage::Response(resp) = init_resp else {
        panic!("expected initialize response");
    };
    let caps = resp
        .result
        .as_ref()
        .and_then(|v| v.get("capabilities"))
        .unwrap_or_else(|| panic!("missing capabilities"));
    let summary = parse_capabilities_summary(caps);
    assert_eq!(summary.sync_kind, TextDocumentSyncKind::Incremental);
    assert_eq!(summary.completion_triggers, vec!['.', ':']);
    assert_eq!(summary.signature_triggers, vec!['(', ',']);
    assert!(summary.supports_folding_range && summary.supports_inlay_hints);
    assert!(summary.supports_pull_diagnostics && summary.supports_rename_prepare);
    assert!(summary.supports_document_formatting);

    send_notif("initialized", json!({}));
    send_notif(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": "file:///C:/repo/main.rs", "languageId": "rust", "version": 1, "text": "fn foo() {}" } }),
    );
    send_notif(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": "file:///C:/repo/main.rs", "version": 2 }, "contentChanges": [{ "range": { "start": { "line": 0, "character": 10 }, "end": { "line": 0, "character": 10 } }, "text": "\n" }] }),
    );
    let _ = send_req(2, "textDocument/completion", json!({}));
    let _ = send_req(3, "textDocument/hover", json!({}));
    let _ = send_req(4, "textDocument/definition", json!({}));
    send_notif("textDocument/didSave", json!({}));
    send_notif("textDocument/didClose", json!({}));
    let _ = send_req(5, "shutdown", json!(null));
    send_notif("exit", json!(null));

    let seen = server_thread
        .join()
        .unwrap_or_else(|_| panic!("server thread panicked"));
    assert_eq!(seen, expected.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
}

#[test]
fn utf16_surrogate_pair_cjk_and_crlf_round_trip() {
    let codec = LspCodec::utf16();
    let text = "line0\r\nlet s = \"🚀你好\"; foo\r\nend";
    let foo_offset = text.find("foo").unwrap_or_else(|| panic!("foo missing"));
    let pos = codec.byte_offset_to_lsp_pos(text, foo_offset);
    assert_eq!(pos.line, 1);
    // Prefix (9) + emoji surrogate pair (2 UTF-16) + two CJK chars (2 UTF-16) + suffix (3) = 16 units.
    assert_eq!(pos.character, 16);
    assert_eq!(codec.lsp_pos_to_byte_offset(text, pos), foo_offset);

    // Out-of-range columns clamp safely without panicking.
    let clamped = codec.lsp_pos_to_byte_offset(
        text,
        LspPosition {
            line: 1,
            character: 999,
        },
    );
    assert!(text.is_char_boundary(clamped));
    // Mid-surrogate offset snaps cleanly to emoji start boundary.
    let emoji_start = text.find('🚀').unwrap_or_else(|| panic!("emoji missing"));
    let mid_offset = codec.lsp_pos_to_byte_offset(
        text,
        LspPosition {
            line: 1,
            character: 10,
        },
    );
    assert_eq!(mid_offset, emoji_start);
}

#[test]
fn windows_drive_uri_canonicalization_and_push_pull_diagnostics_merge() {
    let a = canonicalize_file_uri("file:///c:/Repo/src/main.rs");
    let b = canonicalize_file_uri("file:///C%3A/Repo/src/main.rs");
    let c = path_to_canonical_uri(Path::new(r"\\?\C:\Repo\src\main.rs"));
    assert_eq!(a, "file:///C:/Repo/src/main.rs");
    assert_eq!(a, b);
    assert_eq!(a, c);

    let mut store = PushPullDiagnosticsStore::new();
    let d_err = MergedDiagnostic {
        range: LspRange {
            start: LspPosition {
                line: 1,
                character: 0,
            },
            end: LspPosition {
                line: 1,
                character: 5,
            },
        },
        severity: Some(1),
        code: Some("E0308".to_owned()),
        source: Some("rustc".to_owned()),
        message: "mismatched types".to_owned(),
    };
    let d_warn = MergedDiagnostic {
        severity: Some(2),
        code: Some("dead_code".to_owned()),
        message: "unused".to_owned(),
        ..d_err.clone()
    };
    store.update_push("file:///c:/Repo/src/main.rs", Some(1), vec![d_err.clone()]);
    store.update_pull(
        "file:///C%3A/Repo/src/main.rs",
        Some(2),
        vec![d_err, d_warn],
    );
    // Duplicate error across push and pull must be deduplicated cleanly.
    assert_eq!(store.merged_for_uri(&c).len(), 2);
    assert_eq!(store.counts_for_uri(&a), (1, 1));
    assert_eq!(store.latest_version(&b), Some(2));
    assert_eq!(store.revision(), 2);
}

#[test]
fn stale_ticket_rejected_and_hub_trust_crash_idle_and_coalescer() {
    let doc = DocumentId::new(7);
    let s1 = AnalysisStamp::new(doc, 1, 1, 1, 1, 1, crate::PositionEncodingKind::Utf16);
    let s2 = AnalysisStamp::new(doc, 2, 1, 1, 1, 1, crate::PositionEncodingKind::Utf16);
    let t1 = RequestTicket::new(10, doc, 1, s1);
    assert!(t1.is_fresh(doc, 1, s1));
    assert!(!t1.is_fresh(doc, 2, s1));
    assert!(!t1.is_fresh(doc, 1, s2));

    let mut hub = LspHub::new();
    let root = PathBuf::from(r"C:\workspace\demo");
    let server = DiscoveredServer {
        server_name: "rust-analyzer".to_owned(),
        resolved_path: PathBuf::from(r"C:\bin\rust-analyzer.exe"),
        args: Vec::new(),
        languages: vec!["rust".to_owned()],
        source: DiscoverySource::PathLookup,
    };
    assert!(matches!(
        hub.acquire_with_trust(&server, &root, WorkspaceTrust::Untrusted, "{}", ""),
        HubAcquireOutcome::BlockedUntrusted(_)
    ));
    assert_eq!(hub.instance_count(), 0);
    assert!(matches!(
        hub.acquire_with_trust(&server, &root, WorkspaceTrust::Trusted, "{}", ""),
        HubAcquireOutcome::NeedsConsent(_)
    ));
    let prompt = crate::LspTrustPrompt::new(&server, &root);
    hub.trust_gate_mut().grant_consent(&prompt);
    let key = match hub.acquire_with_trust(&server, &root, WorkspaceTrust::Trusted, "{}", "") {
        HubAcquireOutcome::Acquired(k) => k,
        other => panic!("expected acquired, got {other:?}"),
    };
    assert_eq!(hub.instance_count(), 1);

    for (idx, expected_ms) in CRASH_BACKOFF_MS.iter().enumerate() {
        assert_eq!(
            hub.record_crash(&key),
            CrashDecision::RetryAfter {
                attempt: idx + 1,
                delay: Duration::from_millis(*expected_ms),
            }
        );
    }
    assert_eq!(hub.record_crash(&key), CrashDecision::Exhausted);
    assert!(matches!(
        hub.entry(&key).map(|e| &e.state),
        Some(LspLifecycleState::Failed { .. })
    ));

    let t0 = Instant::now();
    hub.release(&key, t0);
    assert!(hub.evict_idle(t0 + Duration::from_secs(IDLE_SHUTDOWN_SECS - 1)).is_empty());
    assert_eq!(hub.evict_idle(t0 + Duration::from_secs(IDLE_SHUTDOWN_SECS)), vec![key]);
    assert_eq!(hub.instance_count(), 0);

    let mut coalescer = DidChangeCoalescer::default();
    coalescer.record_edits(t0, 3);
    assert_eq!(coalescer.poll_flush(t0 + Duration::from_millis(DID_CHANGE_DEBOUNCE_MS - 1)), None);
    assert_eq!(
        coalescer.poll_flush(t0 + Duration::from_millis(DID_CHANGE_DEBOUNCE_MS)),
        Some(SyncFlushMode::Incremental)
    );
    coalescer.record_edits(t0, DID_CHANGE_FULL_FALLBACK_EDITS + 1);
    assert_eq!(
        coalescer.poll_flush(t0 + Duration::from_millis(DID_CHANGE_DEBOUNCE_MS)),
        Some(SyncFlushMode::FullFallback)
    );

    assert!(BUILTIN_SERVERS.len() >= 10);
    assert!(!builtin_server_configs().is_empty());
    assert!(!servers_for_language("rust").is_empty());
    assert!(!servers_for_language("kotlin").is_empty());
    assert!(!servers_for_language("toml").is_empty());
}

#[test]
fn typed_facade_helpers_hide_serde_json() {
    let params = crate::DiagnosticsParams::from_typed(
        "file:///C:/repo/main.rs".to_owned(),
        Some(3),
        vec![crate::DiagnosticInput {
            range: LspRange {
                start: LspPosition {
                    line: 0,
                    character: 1,
                },
                end: LspPosition {
                    line: 0,
                    character: 4,
                },
            },
            severity: Some(1),
            code: Some("E0001".to_owned()),
            source: Some("rustc".to_owned()),
            message: "typed error".to_owned(),
        }],
    );
    assert_eq!(params.uri, "file:///C:/repo/main.rs");
    assert_eq!(params.version, Some(3));
    assert_eq!(params.diagnostics.len(), 1);

    let (client, peer) = ChannelTransport::pair();
    let session = crate::LspSession::new(std::sync::Arc::new(client))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let server = std::thread::Builder::new()
        .name("kode-lsp-typed-mock".to_owned())
        .spawn(move || {
            let msg = peer
                .receive(Duration::from_secs(2))
                .unwrap_or_else(|e| panic!("{e:?}"))
                .unwrap_or_else(|| panic!("timeout"));
            if let JsonRpcMessage::Request(req) = msg {
                assert_eq!(req.method, "initialize");
                peer.respond_initialize_utf16(req.id)
                    .unwrap_or_else(|e| panic!("{e:?}"));
            } else {
                panic!("expected initialize");
            }
            let notif = peer
                .receive(Duration::from_secs(2))
                .unwrap_or_else(|e| panic!("{e:?}"))
                .unwrap_or_else(|| panic!("timeout"));
            assert_eq!(method_of(&notif).as_deref(), Some("initialized"));
        })
        .unwrap_or_else(|e| panic!("{e}"));

    let mut req = session
        .initialize_workspace(
            Some("file:///C:/repo"),
            Duration::from_secs(2),
            crate::CancellationToken::default(),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    let resp = req
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let enc = session
        .accept_initialize_response(&resp.response)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(enc, crate::PositionEncodingKind::Utf16);
    server.join().unwrap_or_else(|_| panic!("mock panicked"));
}
