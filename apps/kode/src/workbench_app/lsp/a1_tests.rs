// @author kongweiguang
#![deny(unsafe_code)]

//! A1 LSP sync regression: coalesced edits must flush latest text/revision before hover.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kode_buffer::TextBuffer;
use kode_lsp::{ChannelTransport, JsonRpcMessage};

use super::{LspIntegration, real_ops};

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Mock server captures notification/request ordering for the coalesced sync regression"
)]
fn rapid_typing_flushes_latest_text_and_revision_before_hover() {
    let (transport, peer) = ChannelTransport::pair();
    let seen = Arc::new(Mutex::new(
        Vec::<(String, Option<String>, Option<u64>)>::new(),
    ));
    let seen_bg = Arc::clone(&seen);
    let server = thread::Builder::new()
        .name("mock-lsp-a1".to_owned())
        .spawn(move || {
            let mut synced_version: Option<u64> = None;
            while let Ok(Some(msg)) = peer.receive(Duration::from_millis(800)) {
                match msg {
                    JsonRpcMessage::Request(req) => {
                        let observed = if req.method == "textDocument/hover" {
                            synced_version
                        } else {
                            None
                        };
                        seen_bg
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push((req.method.clone(), None, observed));
                        let _ = if req.method == "initialize" {
                            peer.respond_initialize_utf16(req.id)
                        } else {
                            peer.respond_null(req.id)
                        };
                    }
                    JsonRpcMessage::Notification(notif) => {
                        let is_exit = notif.method == "exit";
                        let (text, version) = match notif.method.as_str() {
                            "textDocument/didOpen" => notif
                                .params
                                .as_ref()
                                .and_then(|params| kode_lsp::DidOpenParams::from_value(params).ok())
                                .map_or((None, None), |params| {
                                    (Some(params.text), Some(params.version))
                                }),
                            "textDocument/didChange" => notif
                                .params
                                .as_ref()
                                .and_then(|params| {
                                    kode_lsp::DidChangeParams::from_value(params).ok()
                                })
                                .map_or((None, None), |params| {
                                    (Some(params.text), Some(params.version))
                                }),
                            _ => (None, None),
                        };
                        if let Some(version) = version {
                            synced_version = Some(version);
                        }
                        seen_bg
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push((notif.method.clone(), text, version));
                        if is_exit {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        })
        .unwrap_or_else(|error| panic!("mock server spawn failed: {error}"));

    let mut lsp = LspIntegration::new().unwrap_or_else(|error| panic!("{error}"));
    lsp.attach_and_initialize("mock-lsp", Arc::new(transport), Some("file:///repo"))
        .unwrap_or_else(|error| panic!("handshake failed: {error}"));
    let mut buffer = TextBuffer::create("C:/repo/src/lib.rs", "fn a() {}\n")
        .unwrap_or_else(|error| panic!("{error}"));
    let _ = lsp
        .refresh_stamp(&buffer, 1)
        .unwrap_or_else(|error| panic!("didOpen failed: {error}"));
    lsp.mark_test_transport_running();

    for _ in 0..20 {
        let offset = buffer.len();
        buffer
            .apply_edit(
                kode_buffer::ByteOffset(offset),
                kode_buffer::ByteOffset(offset),
                "x",
            )
            .unwrap_or_else(|error| panic!("edit failed: {error}"));
        lsp.record_incremental_edit(buffer.id().raw(), offset, offset, "x");
        lsp.advance_stamp(&buffer, 1)
            .unwrap_or_else(|error| panic!("stamp failed: {error}"));
    }
    let latest_text = buffer.read_text().unwrap_or_else(|error| panic!("{error}"));
    let latest_revision = buffer.revision().raw();

    let mut slots = real_ops::async_aux::AsyncAux::default();
    lsp.start_aux(
        &mut slots,
        1,
        1,
        0,
        0,
        real_ops::async_aux::AuxRequest::QuickHover,
    )
    .unwrap_or_else(|error| panic!("hover dispatch failed: {error}"));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut completed = false;
    while Instant::now() < deadline {
        if slots.next().is_some() {
            completed = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(completed, "hover worker did not complete in time");
    lsp.stop_external_server();
    let _ = server.join();

    let entries = seen
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let hover_index = entries
        .iter()
        .position(|(method, _, _)| method == "textDocument/hover")
        .unwrap_or_else(|| panic!("hover request was not received"));
    let change_index = entries[..hover_index]
        .iter()
        .rposition(|(method, _, _)| method == "textDocument/didChange")
        .unwrap_or_else(|| panic!("didChange was not sent before hover"));
    let (_, change_text, change_version) = &entries[change_index];
    assert_eq!(change_text.as_deref(), Some(latest_text.as_str()));
    assert_eq!(*change_version, Some(latest_revision));
    assert_eq!(entries[hover_index].2, Some(latest_revision));
    let did_change_count = entries
        .iter()
        .filter(|(method, _, _)| method == "textDocument/didChange")
        .count();
    assert_eq!(
        did_change_count, 1,
        "rapid keys must coalesce into one didChange"
    );
}

/// Spawns a mock LSP server that rejects the first two hover calls with `-32801` before replying.
fn spawn_hover_retry_server(
    peer: kode_lsp::ChannelPeer,
    hover_calls: Arc<Mutex<Vec<(u64, u64)>>>,
) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name("mock-lsp-quick-hover-retry".to_owned())
        .spawn(move || {
            let mut attempt = 0_u32;
            while let Ok(Some(msg)) = peer.receive(Duration::from_millis(1200)) {
                match msg {
                    JsonRpcMessage::Request(req) if req.method == "initialize" => {
                        let _ = peer.respond_initialize_utf16(req.id);
                    }
                    JsonRpcMessage::Request(req) if req.method == "textDocument/hover" => {
                        let line = req
                            .params
                            .as_ref()
                            .and_then(|p| p.pointer("/position/line"))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(u64::MAX);
                        let ch = req
                            .params
                            .as_ref()
                            .and_then(|p| p.pointer("/position/character"))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(u64::MAX);
                        hover_calls
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((line, ch));
                        attempt += 1;
                        let kode_lsp::RpcId::Number(id) = req.id else {
                            continue;
                        };
                        let body = if attempt <= 2 {
                            format!(
                                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":-32801,\"message\":\"content modified\"}}}}"
                            )
                        } else {
                            format!(
                                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"contents\":{{\"kind\":\"markdown\",\"value\":\"```rust\\npub fn compute_value(a: i32, b: i32) -> i32\\n```\\n---\\nAdds two integers and doubles the result.\"}}}}}}"
                            )
                        };
                        let _ = peer.send_raw_body(body.into_bytes());
                    }
                    JsonRpcMessage::Notification(notif) if notif.method == "exit" => break,
                    _ => {}
                }
            }
        })
        .unwrap_or_else(|error| panic!("mock server spawn failed: {error}"))
}

#[test]
fn quick_hover_retries_content_modified_and_encodes_utf16_column() {
    let (transport, peer) = ChannelTransport::pair();
    let hover_calls = Arc::new(Mutex::new(Vec::<(u64, u64)>::new()));
    let server = spawn_hover_retry_server(peer, Arc::clone(&hover_calls));

    let mut lsp = LspIntegration::new().unwrap_or_else(|error| panic!("{error}"));
    lsp.attach_and_initialize("mock-lsp", Arc::new(transport), Some("file:///repo"))
        .unwrap_or_else(|error| panic!("handshake failed: {error}"));
    let source = "let s = \"你好\"; let ans = compute_value(2, 3);\n";
    let buffer =
        TextBuffer::create("C:/repo/src/main.rs", source).unwrap_or_else(|e| panic!("{e}"));
    let _ = lsp
        .refresh_stamp(&buffer, 1)
        .unwrap_or_else(|error| panic!("didOpen failed: {error}"));
    lsp.mark_test_transport_running();

    let offset = source
        .find("compute_value")
        .unwrap_or_else(|| panic!("target symbol missing")) as u64;
    let expected_utf16_col = source[..offset as usize].encode_utf16().count() as u64;
    let mut slots = real_ops::async_aux::AsyncAux::default();
    lsp.start_aux(
        &mut slots,
        1,
        1,
        offset,
        0,
        real_ops::async_aux::AuxRequest::QuickHover,
    )
    .unwrap_or_else(|error| panic!("hover dispatch failed: {error}"));

    let deadline = Instant::now() + Duration::from_secs(4);
    let mut received = None;
    while Instant::now() < deadline {
        if let Some(done) = slots.next() {
            received = Some(done);
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    lsp.stop_external_server();
    let _ = server.join();

    let done = received.unwrap_or_else(|| panic!("quick hover worker did not complete"));
    match done.value {
        Ok(real_ops::async_aux::AuxValue::QuickHover(Some(card))) => {
            let rendered = format!("{card:?}");
            assert!(
                rendered.contains("compute_value"),
                "expected signature in hover card: {rendered}"
            );
            assert!(
                rendered.contains("Adds two integers"),
                "expected doc comment in hover card: {rendered}"
            );
        }
        other => panic!("expected real QuickHover card after -32801 retry, got {other:?}"),
    }
    let calls = hover_calls.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(calls.len(), 3, "expected 2 retries after -32801");
    assert!(calls.iter().all(|&(line, col)| line == 0 && col == expected_utf16_col));
}
