// @author kongweiguang
#![deny(unsafe_code)]

//! Session response loop and cancellation cleanup kept separate from the public facade.

use std::sync::mpsc::Receiver;
use std::sync::{Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use serde_json::Value;

use kode_core::services::RequestId;

use crate::error::LspError;
use crate::protocol::{CancelRequestParams, DiagnosticsParams, JsonRpcMessage};
use crate::stamp::AnalysisStamp;

use super::{
    ACTIVE_DISPATCH_POLL, IDLE_DISPATCH_WAIT, SessionInner, SessionState, StampedDiagnostics,
    StampedResponse,
};

/// Validates that the stamp belongs to this process generation and encoding.
pub(super) fn validate_stamp_header(
    state: &SessionState,
    stamp: AnalysisStamp,
) -> Result<(), LspError> {
    if !state.connected {
        return Err(LspError::Disconnected);
    }
    if stamp.server_generation != state.server_generation
        || stamp.position_encoding != state.position_encoding
    {
        return Err(LspError::StampMismatch);
    }
    Ok(())
}

/// Validates the document's exact current stamp, including language revision.
pub(super) fn validate_current_stamp(
    state: &SessionState,
    stamp: AnalysisStamp,
) -> Result<(), LspError> {
    validate_stamp_header(state, stamp)?;
    let Some(document) = state.documents.get(&stamp.document_id) else {
        return Err(LspError::StampMismatch);
    };
    if document.stamp != stamp {
        return Err(LspError::StampMismatch);
    }
    if let Some(reason) = document.sync_ineligible {
        return Err(LspError::SyncIneligible(reason));
    }
    if document.uri.is_some() && document.synced_stamp != Some(stamp) {
        return Err(LspError::StampMismatch);
    }
    Ok(())
}

/// Chooses the dispatcher wait: a real deadline when work is pending, otherwise a long idle park.
///
/// Pending requests are polled at `ACTIVE_DISPATCH_POLL` so token cancellations and deadlines are
/// observed promptly; an idle connected session blocks for an hour, which the transport `wake`
/// call interrupts when a new request arrives or the transport is replaced.
fn dispatch_wait(state: &SessionState) -> Duration {
    if state.pending.is_empty() {
        return IDLE_DISPATCH_WAIT;
    }
    let now = Instant::now();
    state
        .pending
        .values()
        .map(|pending| pending.deadline.saturating_duration_since(now))
        .min()
        .unwrap_or(IDLE_DISPATCH_WAIT)
        .min(ACTIVE_DISPATCH_POLL)
        .max(Duration::from_millis(1))
}

/// Runs cancellation and deadline cleanup, then blocks on the transport until work or a wake.
pub(super) fn dispatch_loop(session: Weak<SessionInner>, wake_rx: Receiver<()>) {
    loop {
        let Some(inner) = session.upgrade() else {
            break;
        };
        #[cfg(test)]
        inner
            .dispatch_wakes
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        sweep_pending(&inner);
        let (generation, connected, shutdown, wait) = {
            let state = lock_recover(&inner.state);
            (
                state.server_generation,
                state.connected,
                state.shutdown,
                dispatch_wait(&state),
            )
        };
        if shutdown {
            break;
        }
        if !connected {
            // Park without polling until `restart` signals a replacement transport.
            drop(inner);
            match wake_rx.recv() {
                Ok(()) => continue,
                Err(_) => break,
            }
        }
        let result = inner.client.transport().receive(wait);
        let mut state = lock_recover(&inner.state);
        if state.shutdown {
            break;
        }
        if state.server_generation != generation {
            continue;
        }
        match result {
            Ok(Some(JsonRpcMessage::Response(response))) => {
                if let Some(id) = response.id.request_id()
                    && let Some(pending) = state.pending.remove(&id)
                {
                    let stamp = pending.stamp;
                    let cancelled = pending.cancellation.is_cancelled();
                    let result = if stamp
                        .is_some_and(|stamp| validate_current_stamp(&state, stamp).is_err())
                    {
                        Err(LspError::StaleResponseDropped)
                    } else if cancelled {
                        Err(LspError::Cancelled)
                    } else {
                        Ok(StampedResponse { stamp, response })
                    };
                    if cancelled {
                        drop(state);
                        let _ = inner.client.send_notification(
                            "$/cancelRequest",
                            CancelRequestParams { id }.to_value().ok(),
                        );
                    }
                    let _ = pending.sender.send(result);
                }
            }
            Ok(Some(JsonRpcMessage::Notification(notification))) => {
                dispatch_notification(&inner, &state, notification.method, notification.params);
            }
            Ok(Some(JsonRpcMessage::Request(request))) => {
                // Drop lock before replying so transport backpressure cannot deadlock state access.
                drop(state);
                handle_server_request(&inner, request);
            }
            Ok(None) => {}
            Err(_) => {
                state.connected = false;
                fail_pending(&mut state, LspError::Disconnected);
            }
        }
    }
}

/// Replies to server-originated JSON-RPC requests so real language servers never stall.
fn handle_server_request(inner: &SessionInner, request: crate::protocol::JsonRpcRequest) {
    match request.method.as_str() {
        "window/workDoneProgress/create"
        | "client/registerCapability"
        | "client/unregisterCapability" => {
            let _ = inner
                .client
                .send_response(request.id, Some(Value::Null), None);
        }
        "workspace/configuration" => {
            let count = request
                .params
                .as_ref()
                .and_then(|p| p.get("items"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let result = Value::Array(vec![Value::Null; count]);
            let _ = inner.client.send_response(request.id, Some(result), None);
        }
        "workspace/workspaceFolders" => {
            let _ = inner
                .client
                .send_response(request.id, Some(Value::Null), None);
        }
        _ => {
            let _ = inner.client.send_response(
                request.id,
                None,
                Some(crate::protocol::JsonRpcError {
                    code: -32601,
                    message: format!("unsupported client request: {}", request.method),
                    data: None,
                }),
            );
        }
    }
}

/// Publishes diagnostics matching the active document snapshot.
///
/// Unversioned payloads (`version: None`) are accepted because servers such as gopls, clangd,
/// pyright, and yaml-language-server routinely omit the optional field; explicitly older versions
/// are dropped as stale.
fn dispatch_notification(
    inner: &SessionInner,
    state: &SessionState,
    method: String,
    params: Option<Value>,
) {
    if method != "textDocument/publishDiagnostics" {
        return;
    }
    let Some(params) = params else {
        return;
    };
    let Ok(params) = DiagnosticsParams::from_value(&params) else {
        return;
    };
    let canonical_uri = crate::codec::canonicalize_file_uri(&params.uri);
    let Some(document) = state.documents.values().find(|document| {
        document.uri.as_deref().is_some_and(|u| {
            u == params.uri || crate::codec::canonicalize_file_uri(u) == canonical_uri
        })
    }) else {
        return;
    };
    if document.sync_ineligible.is_some()
        || (document.uri.is_some() && document.synced_stamp != Some(document.stamp))
        || params
            .version
            .is_some_and(|version| version < document.version)
        || document.stamp.server_generation != state.server_generation
        || document.stamp.position_encoding != state.position_encoding
    {
        return;
    }
    let _ = inner.notification_sender.try_send(StampedDiagnostics {
        stamp: document.stamp,
        params,
    });
}

/// Removes a pending request, marks its token cancelled under the same lock, and notifies the peer.
pub(super) fn cancel_pending(session: &SessionInner, id: RequestId) -> bool {
    let pending = {
        let mut state = lock_recover(&session.state);
        let removed = state.pending.remove(&id);
        if let Some(entry) = &removed {
            entry.cancellation.cancel();
        }
        removed
    };
    let Some(pending) = pending else {
        return false;
    };
    let _ = session.client.send_notification(
        "$/cancelRequest",
        CancelRequestParams { id }.to_value().ok(),
    );
    let _ = pending.sender.send(Err(LspError::Cancelled));
    let _ = session.wake_tx.send(());
    true
}

/// Cancels tokens and deadlines on the dispatcher thread, independent of UI polling.
fn sweep_pending(session: &SessionInner) {
    let now = Instant::now();
    let mut cancelled = Vec::new();
    {
        let mut state = lock_recover(&session.state);
        let ids: Vec<_> = state
            .pending
            .iter()
            .filter_map(|(id, pending)| {
                (pending.cancellation.is_cancelled() || now >= pending.deadline)
                    .then_some((*id, pending.cancellation.is_cancelled()))
            })
            .collect();
        for (id, was_cancelled) in ids {
            if let Some(pending) = state.pending.remove(&id) {
                cancelled.push((id, pending, was_cancelled));
            }
        }
    }
    for (id, pending, was_cancelled) in cancelled {
        let _ = session.client.send_notification(
            "$/cancelRequest",
            CancelRequestParams { id }.to_value().ok(),
        );
        let error = if was_cancelled {
            LspError::Cancelled
        } else {
            LspError::Timeout
        };
        let _ = pending.sender.send(Err(error));
    }
}

/// Fails stamped work as stale on restart and unscoped work as disconnected.
pub(super) fn fail_pending_on_restart(state: &mut SessionState) {
    for (_, pending) in state.pending.drain() {
        let error = if pending.stamp.is_some() {
            LspError::StaleResponseDropped
        } else {
            LspError::Disconnected
        };
        let _ = pending.sender.send(Err(error));
    }
}

/// Fails every outstanding ticket after EOF or process exit.
fn fail_pending(state: &mut SessionState, error: LspError) {
    for (_, pending) in state.pending.drain() {
        let _ = pending.sender.send(Err(error.clone()));
    }
}

/// Recovers poisoned mutex state while preserving the last complete session snapshot.
pub(super) fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
