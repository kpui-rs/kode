// @author kongweiguang
#![cfg(test)]

//! Deterministic channel-server races for independent interaction slots.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kode_lsp::{
    CancellationToken, ChannelPeer, ChannelTransport, DidChangeParams, DidOpenParams, DocumentId,
    JsonRpcMessage, JsonRpcRequest, LspDocumentSnapshot, LspSession, RpcId, Utf8Position,
};

use super::{
    AsyncNavigation, InteractionContext, InteractionSlot, InteractionValue, NavigationKind,
    QueryFailure, SessionIdentity,
};
use crate::fixture::host::AsyncWakeHandle;

const WAIT: Duration = Duration::from_secs(2);

/// Initializes one mock session without launching a process or a GUI.
fn server() -> (
    Arc<LspSession>,
    ChannelPeer,
    LspDocumentSnapshot,
    InteractionContext,
) {
    let (transport, peer) = ChannelTransport::pair();
    let session =
        Arc::new(LspSession::new(Arc::new(transport)).unwrap_or_else(|e| panic!("session: {e:?}")));
    let mut initialize = session
        .initialize_workspace(None, WAIT, CancellationToken::default())
        .unwrap_or_else(|e| panic!("initialize: {e:?}"));
    let request = expect_request(&peer, "initialize");
    peer.respond_initialize_utf16(request.id)
        .unwrap_or_else(|e| panic!("initialize reply: {e:?}"));
    let response = initialize
        .recv_timeout(WAIT)
        .unwrap_or_else(|e| panic!("initialize result: {e:?}"));
    session
        .accept_initialize_response(&response.response)
        .unwrap_or_else(|e| panic!("capabilities: {e:?}"));
    assert!(matches!(receive(&peer), JsonRpcMessage::Notification(_)));
    let stamp = session.analysis_stamp(DocumentId::new(77), 1, 0, 0, 1);
    let uri = "file:///workspace/main.rs";
    let text = "fn main() { value(); }\n";
    session
        .did_open(
            stamp,
            DidOpenParams {
                uri: uri.to_owned(),
                language_id: "rust".to_owned(),
                version: 1,
                text: text.to_owned(),
            },
        )
        .unwrap_or_else(|e| panic!("open: {e:?}"));
    assert!(matches!(receive(&peer), JsonRpcMessage::Notification(_)));
    let doc = LspDocumentSnapshot::from_parts(
        stamp,
        uri.to_owned(),
        text,
        Vec::<(String, Arc<str>)>::new(),
    );
    let context = InteractionContext {
        workspace_gen: 4,
        server_gen: stamp.server_generation,
        session_identity: SessionIdentity(Arc::clone(&session)),
        uri: uri.to_owned(),
        doc_version: 1,
        editor_view_id: 9,
    };
    (session, peer, doc, context)
}

/// Rebuilds an independent immutable snapshot for concurrent requests.
fn copy_doc(doc: &LspDocumentSnapshot) -> LspDocumentSnapshot {
    LspDocumentSnapshot::from_parts(
        doc.stamp(),
        doc.uri().to_owned(),
        doc.text(),
        Vec::<(String, Arc<str>)>::new(),
    )
}

/// Reads the next mock-server message with a finite failure deadline.
fn receive(peer: &ChannelPeer) -> JsonRpcMessage {
    peer.receive(WAIT)
        .unwrap_or_else(|e| panic!("receive: {e:?}"))
        .unwrap_or_else(|| panic!("server receive timed out"))
}

/// Receives and identifies the exact method dispatched by the worker.
fn expect_request(peer: &ChannelPeer, method: &str) -> JsonRpcRequest {
    let JsonRpcMessage::Request(request) = receive(peer) else {
        panic!("expected {method} request");
    };
    assert_eq!(request.method, method);
    request
}

/// Replies with a raw JSON value so the application tests need no JSON dependency.
fn reply(peer: &ChannelPeer, request: &JsonRpcRequest, result: &str) {
    let RpcId::Number(id) = request.id else {
        panic!("expected numeric request id");
    };
    let body = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}");
    peer.send_raw_body(body.into_bytes())
        .unwrap_or_else(|e| panic!("reply: {e:?}"));
}

/// Waits for wake-driven results without assuming worker scheduling order.
fn completed(
    slots: &mut AsyncNavigation,
    count: usize,
    wake: &AsyncWakeHandle,
) -> Vec<super::InteractionCompletion> {
    let deadline = Instant::now() + WAIT;
    let mut out = Vec::new();
    let mut woke = false;
    while Instant::now() < deadline && out.len() < count {
        woke |= wake.take();
        while let Some(item) = slots.next() {
            out.push(item);
        }
        std::thread::yield_now();
    }
    assert_eq!(out.len(), count, "worker results timed out");
    while !woke && Instant::now() < deadline {
        woke = wake.take();
        std::thread::yield_now();
    }
    assert!(woke, "a worker completion must wake the host");
    out
}

/// Superseded hover replies cannot cancel or overwrite an independent definition request.
#[test]
fn superseded_hover_is_cancelled_and_late_reply_cannot_clobber_navigation() {
    let (session, peer, doc, context) = server();
    let wake = AsyncWakeHandle::default();
    let mut slots = AsyncNavigation::default();
    let pos = Utf8Position::new(0, 3);
    let old = slots
        .start(
            session.clone(),
            copy_doc(&doc),
            context.clone(),
            3,
            1,
            None,
            pos,
            None,
            Some(wake.clone()),
        )
        .unwrap_or_else(|e| panic!("hover 1: {e}"));
    let old_request = expect_request(&peer, "textDocument/hover");
    let nav = slots
        .start(
            session.clone(),
            copy_doc(&doc),
            context.clone(),
            3,
            1,
            None,
            pos,
            Some(NavigationKind::Definition),
            Some(wake.clone()),
        )
        .unwrap_or_else(|e| panic!("navigation: {e}"));
    let nav_request = expect_request(&peer, "textDocument/definition");
    let latest = slots
        .start(
            session,
            doc,
            context,
            3,
            2,
            None,
            pos,
            None,
            Some(wake.clone()),
        )
        .unwrap_or_else(|e| panic!("hover 2: {e}"));
    let mut cancelled = false;
    let mut new_request = None;
    while !cancelled || new_request.is_none() {
        match receive(&peer) {
            JsonRpcMessage::Notification(notification)
                if notification.method == "$/cancelRequest" =>
            {
                let params = notification
                    .params
                    .as_ref()
                    .and_then(|v| kode_lsp::CancelRequestParams::from_value(v).ok())
                    .unwrap_or_else(|| panic!("cancel params"));
                assert_eq!(Some(params.id), old_request.id.request_id());
                cancelled = true;
            }
            JsonRpcMessage::Request(request) if request.method == "textDocument/hover" => {
                new_request = Some(request);
            }
            other => panic!("unexpected mock message: {other:?}"),
        }
    }
    let new_request = new_request.unwrap_or_else(|| panic!("missing hover 2"));
    reply(&peer, &new_request, "{\"contents\":\"new documentation\"}");
    reply(&peer, &nav_request, "null");
    reply(
        &peer,
        &old_request,
        "{\"contents\":\"stale documentation\"}",
    );
    let results = completed(&mut slots, 2, &wake);
    assert!(results.iter().any(|r| r.fence == nav && matches!(&r.value, Ok(InteractionValue::Navigation(NavigationKind::Definition, values)) if values.is_empty())));
    assert!(results.iter().any(|r| r.fence == latest && matches!(&r.value, Ok(InteractionValue::Hover(Some(card))) if matches!(card.blocks.as_slice(), [kode_lsp::HoverBlock::TextLine(line)] if line == "new documentation"))));
    assert!(!results.iter().any(|r| r.fence == old));
}

/// Ctrl release cancels the hover request and ignores a server that sends a late response anyway.
#[test]
fn teardown_cancels_hover_even_if_server_replies_late() {
    let (session, peer, doc, context) = server();
    let wake = AsyncWakeHandle::default();
    let mut slots = AsyncNavigation::default();
    slots
        .start(
            session,
            doc,
            context,
            3,
            1,
            None,
            Utf8Position::new(0, 3),
            None,
            Some(wake.clone()),
        )
        .unwrap_or_else(|e| panic!("hover: {e}"));
    let request = expect_request(&peer, "textDocument/hover");
    slots.cancel(InteractionSlot::Hover);
    let JsonRpcMessage::Notification(notification) = receive(&peer) else {
        panic!("expected cancellation");
    };
    assert_eq!(notification.method, "$/cancelRequest");
    let params = notification
        .params
        .as_ref()
        .and_then(|v| kode_lsp::CancelRequestParams::from_value(v).ok())
        .unwrap_or_else(|| panic!("cancel params"));
    assert_eq!(Some(params.id), request.id.request_id());
    reply(&peer, &request, "{\"contents\":\"late\"}");
    let deadline = Instant::now() + WAIT;
    let mut woke = false;
    while Instant::now() < deadline && !woke {
        woke = wake.take();
        std::thread::yield_now();
    }
    assert!(woke, "cancelled worker must wake the host");
    assert!(slots.next().is_none());
}

/// Distinct server sessions remain fenced even when both use the same local generation number.
#[test]
fn replacing_session_cannot_reuse_an_inflight_fence() {
    let (session, _peer, _doc, context) = server();
    let (transport, _peer) = ChannelTransport::pair();
    let replacement =
        Arc::new(LspSession::new(Arc::new(transport)).unwrap_or_else(|e| panic!("session: {e:?}")));
    assert_eq!(session.server_generation(), replacement.server_generation());
    let mut live = context.clone();
    live.session_identity = SessionIdentity(replacement);
    assert_ne!(context, live);
}

/// Edits and server restarts turn pending responses into silent stale failures.
#[test]
fn edit_and_server_restart_invalidate_pending_results() {
    let (session, peer, doc, context) = server();
    let wake = AsyncWakeHandle::default();
    let mut slots = AsyncNavigation::default();
    slots
        .start(
            session.clone(),
            copy_doc(&doc),
            context.clone(),
            3,
            1,
            None,
            Utf8Position::new(0, 3),
            Some(NavigationKind::Definition),
            Some(wake.clone()),
        )
        .unwrap_or_else(|e| panic!("definition: {e}"));
    let request = expect_request(&peer, "textDocument/definition");
    let new_stamp = session.analysis_stamp(doc.stamp().document_id, 2, 0, 0, 1);
    session
        .did_change(
            new_stamp,
            DidChangeParams {
                uri: context.uri.clone(),
                version: 2,
                text: "fn changed() {}\n".to_owned(),
            },
        )
        .unwrap_or_else(|e| panic!("change: {e:?}"));
    assert!(matches!(receive(&peer), JsonRpcMessage::Notification(_)));
    reply(&peer, &request, "null");
    let result = completed(&mut slots, 1, &wake).remove(0);
    assert!(matches!(result.value, Err(QueryFailure::Stale)));
    let changed_doc = LspDocumentSnapshot::from_parts(
        new_stamp,
        context.uri.clone(),
        "fn changed() {}\n",
        Vec::<(String, Arc<str>)>::new(),
    );
    let mut changed_context = context.clone();
    changed_context.doc_version = 2;
    slots
        .start(
            session.clone(),
            changed_doc,
            changed_context,
            3,
            1,
            None,
            Utf8Position::new(0, 3),
            Some(NavigationKind::Definition),
            Some(wake.clone()),
        )
        .unwrap_or_else(|e| panic!("second definition: {e}"));
    let _in_flight = expect_request(&peer, "textDocument/definition");
    let (replacement, _replacement_peer) = ChannelTransport::pair();
    session
        .restart(Arc::new(replacement))
        .unwrap_or_else(|e| panic!("restart: {e:?}"));
    let restarted = completed(&mut slots, 1, &wake).remove(0);
    assert!(matches!(restarted.value, Err(QueryFailure::Stale)));
    assert_ne!(session.server_generation(), context.server_gen);
}

/// Mouse hover retries transient `-32801 content modified` responses and returns the real card.
#[test]
fn mouse_hover_retries_content_modified_and_returns_real_card() {
    let (session, peer, doc, context) = server();
    let wake = AsyncWakeHandle::default();
    let mut slots = AsyncNavigation::default();
    slots
        .start(
            session,
            doc,
            context,
            3,
            1,
            None,
            Utf8Position::new(0, 3),
            None,
            Some(wake.clone()),
        )
        .unwrap_or_else(|e| panic!("hover: {e}"));
    for attempt in 1..=3 {
        let req = expect_request(&peer, "textDocument/hover");
        let RpcId::Number(id) = req.id else {
            panic!("expected numeric request id");
        };
        let body = if attempt <= 2 {
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":-32801,\"message\":\"content modified\"}}}}"
            )
        } else {
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"contents\":\"real mouse hover doc\"}}}}"
            )
        };
        peer.send_raw_body(body.into_bytes())
            .unwrap_or_else(|e| panic!("reply: {e:?}"));
    }
    let result = completed(&mut slots, 1, &wake).remove(0);
    assert!(matches!(
        &result.value,
        Ok(InteractionValue::Hover(Some(card)))
            if matches!(
                card.blocks.as_slice(),
                [kode_lsp::HoverBlock::TextLine(line)] if line == "real mouse hover doc"
            )
    ));
}
