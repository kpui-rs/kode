// @author kongweiguang

//! Deterministic tests for grants, quotas, edits, audit, and panel validation.

mod panels;

use std::fmt::Debug;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use super::error::{PluginHostError, PluginQuota};
use super::rpc::{PluginRpcRequest, PluginRpcResponse};
use super::transport::{CancellationToken, InProcessDuplexTransport, PluginRpcTransport};
use super::{PluginHost, PluginRpcStatus};
use kode_core::WorkspaceId;
use kode_core::services::{
    DocumentId, DocumentSnapshot, EditOutcome, EditTransaction, ExtensionGrantIdentity,
    GrantBoundary, GrantCapability, GrantError, RequestId, TextEdit, WorkspaceUri,
};

/// Response behavior for one deterministic extension test peer.
#[derive(Debug)]
struct PlannedTransport {
    payload: Option<Vec<u8>>,
    item_count: u32,
}

impl PluginRpcTransport for PlannedTransport {
    /// Returns a fixed bounded response or echoes the opaque request payload.
    fn exchange(
        &self,
        request: &PluginRpcRequest,
        cancellation: &CancellationToken,
    ) -> Result<PluginRpcResponse, PluginHostError> {
        if cancellation.is_cancelled() {
            return Err(PluginHostError::Cancelled);
        }
        let payload = self
            .payload
            .clone()
            .unwrap_or_else(|| request.payload().to_vec());
        Ok(PluginRpcResponse::success(request.request_id(), payload)
            .with_item_count(self.item_count))
    }

    /// Planned test responses have no persistent transport state to cancel.
    fn cancel(&self, _request_id: RequestId) {}
}

/// Blocking peer that exits only after the host cancels its request token.
#[derive(Debug)]
struct BlockingTransport {
    started: Sender<RequestId>,
    cancellations: AtomicUsize,
}

impl PluginRpcTransport for BlockingTransport {
    /// Announces the active request and waits until revocation cancels it.
    fn exchange(
        &self,
        request: &PluginRpcRequest,
        cancellation: &CancellationToken,
    ) -> Result<PluginRpcResponse, PluginHostError> {
        self.started
            .send(request.request_id())
            .map_err(|_| PluginHostError::TransportClosed)?;
        while !cancellation.is_cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(PluginHostError::Cancelled)
    }

    /// Counts cancellation delivery while the shared token interrupts the active call.
    fn cancel(&self, _request_id: RequestId) {
        self.cancellations.fetch_add(1, Ordering::Relaxed);
    }
}

/// Creates one stable extension identity with no secret or provider-controlled metadata.
fn identity() -> ExtensionGrantIdentity {
    ExtensionGrantIdentity {
        extension_id: kode_core::services::ExtensionId::new(17),
        install_id: 23,
        artifact_id: "sha256:reference-plugin".to_owned(),
        workspace_id: Some(WorkspaceId::new(31)),
    }
}

/// Creates a host with a fixed response peer for one isolated behavior test.
fn planned_host(
    approved: impl IntoIterator<Item = GrantCapability>,
    payload: Option<Vec<u8>>,
    item_count: u32,
) -> PluginHost {
    PluginHost::new(
        identity(),
        approved,
        Arc::new(PlannedTransport {
            payload,
            item_count,
        }),
    )
}

/// Converts a result to its value while preserving a useful test failure message.
fn must<T, E: Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("unexpected error: {error:?}"),
    }
}

/// Checks every frozen capability at both boundaries and revokes every active request in flight.
#[test]
fn all_18_capabilities_allow_deny_and_revoke_before_commit() {
    for (request_id, capability) in (1000_u128..).zip(GrantCapability::ALL) {
        let (started, receiver) = mpsc::channel();
        let transport = Arc::new(BlockingTransport {
            started,
            cancellations: AtomicUsize::new(0),
        });
        let host = PluginHost::new(
            identity(),
            [],
            Arc::clone(&transport) as Arc<dyn PluginRpcTransport>,
        );
        assert_eq!(
            host.check_capability(capability, GrantBoundary::Execution),
            Err(PluginHostError::Grant(GrantError::Denied))
        );
        assert_eq!(
            host.check_capability(capability, GrantBoundary::Commit),
            Err(PluginHostError::Grant(GrantError::Denied))
        );
        host.approve(capability);
        assert_eq!(
            host.check_capability(capability, GrantBoundary::Execution),
            Ok(())
        );
        assert_eq!(
            host.check_capability(capability, GrantBoundary::Commit),
            Ok(())
        );
        host.deny(capability);
        assert_eq!(
            host.check_capability(capability, GrantBoundary::Execution),
            Err(PluginHostError::Grant(GrantError::Denied))
        );
        assert_eq!(
            host.check_capability(capability, GrantBoundary::Commit),
            Err(PluginHostError::Grant(GrantError::Denied))
        );
        host.approve(capability);

        let request = PluginRpcRequest::new(RequestId::new(request_id), capability, vec![1]);
        let worker_host = host.clone();
        let worker = std::thread::Builder::new()
            .name("wp31-revoke-capability-worker".to_owned())
            .spawn(move || worker_host.execute(request))
            .unwrap_or_else(|error| panic!("failed to spawn revoke capability worker: {error}"));
        must(receiver.recv_timeout(Duration::from_secs(2)));
        host.revoke(capability);
        assert_eq!(
            must(worker.join()),
            Err(PluginHostError::Grant(GrantError::Revoked))
        );
        assert_eq!(transport.cancellations.load(Ordering::Relaxed), 1);
    }
}

/// Denies a capability newly requested by an artifact until the host records re-consent.
#[test]
fn artifact_upgrade_requires_reconsent_for_new_capability() {
    let host = planned_host([GrantCapability::EditorRead], None, 0);
    let mut next = identity();
    next.artifact_id = "sha256:upgraded-plugin".to_owned();
    assert_eq!(
        host.approve_upgrade(
            next.clone(),
            [GrantCapability::EditorRead, GrantCapability::NetworkHttp],
            false,
        ),
        Err(PluginHostError::ReconsentRequired(vec![
            GrantCapability::NetworkHttp
        ]))
    );
    assert_eq!(
        host.check_capability(GrantCapability::NetworkHttp, GrantBoundary::Execution),
        Err(PluginHostError::Grant(GrantError::Denied))
    );
    must(host.approve_upgrade(
        next,
        [GrantCapability::EditorRead, GrantCapability::NetworkHttp],
        true,
    ));
    assert_eq!(host.generation(), 2);
    assert_eq!(host.identity().artifact_id, "sha256:upgraded-plugin");
    assert_eq!(
        host.check_capability(GrantCapability::NetworkHttp, GrantBoundary::Commit),
        Ok(())
    );
}

/// Applies a grouped edit once and replays its cached idempotent revision outcome.
#[test]
fn edit_request_replay_applies_once_and_returns_cached_outcome() {
    let host = planned_host([GrantCapability::EditorEdit], None, 0);
    let uri = must(WorkspaceUri::parse("file:///workspace/demo.txt"));
    let snapshot = DocumentSnapshot::new(DocumentId::new(41), 7, 3, uri, "alpha");
    let range = must(snapshot.slice(0, 5));
    let request_id = RequestId::new(55);
    let transaction = EditTransaction::new(
        snapshot.document_id(),
        snapshot.revision(),
        snapshot.source_generation(),
        request_id,
        "extension:formatter",
        vec![TextEdit {
            range,
            replacement: "ALPHA".to_owned(),
        }],
    );
    let request = PluginRpcRequest::new(
        request_id,
        GrantCapability::EditorEdit,
        b"edit-wire".to_vec(),
    )
    .with_resource_id(snapshot.document_id().raw());
    let first = must(host.apply_edit(&request, &transaction, &snapshot));
    assert!(matches!(first, EditOutcome::Applied(ref updated) if updated.text() == "ALPHA"));
    assert_eq!(
        must(host.apply_edit(&request, &transaction, &snapshot)),
        EditOutcome::AlreadyApplied {
            resulting_revision: 8,
        }
    );
}

/// Rejects every default document and per-document contribution quota overflow.
#[test]
fn default_read_decoration_and_diagnostic_quotas_are_enforced() {
    let read_host = planned_host(
        [GrantCapability::EditorRead],
        Some(vec![0; 256 * 1024 + 1]),
        0,
    );
    let read = PluginRpcRequest::new(RequestId::new(1), GrantCapability::EditorRead, vec![]);
    assert_eq!(
        read_host.execute(read),
        Err(PluginHostError::QuotaExceeded(
            PluginQuota::DocumentReadBytes
        ))
    );

    let decoration_host = planned_host([GrantCapability::EditorDecorations], Some(vec![]), 10_001);
    let decorations = PluginRpcRequest::new(
        RequestId::new(2),
        GrantCapability::EditorDecorations,
        vec![],
    )
    .with_resource_id(200);
    assert_eq!(
        decoration_host.execute(decorations),
        Err(PluginHostError::QuotaExceeded(
            PluginQuota::DecorationsPerDocument
        ))
    );

    let diagnostics_host = planned_host([GrantCapability::DiagnosticsPublish], Some(vec![]), 5_001);
    let diagnostics = PluginRpcRequest::new(
        RequestId::new(3),
        GrantCapability::DiagnosticsPublish,
        vec![],
    )
    .with_resource_id(201);
    assert_eq!(
        diagnostics_host.execute(diagnostics),
        Err(PluginHostError::QuotaExceeded(
            PluginQuota::DiagnosticsPerDocument
        ))
    );
}

/// Enforces the one-mebibyte request body cap before a transport can receive it.
#[test]
fn default_rpc_quota_rejects_payload_over_one_mebibyte() {
    let host = planned_host([GrantCapability::EditorRead], None, 0);
    let request = PluginRpcRequest::new(
        RequestId::new(4),
        GrantCapability::EditorRead,
        vec![0; 1024 * 1024],
    );
    assert_eq!(
        host.execute(request),
        Err(PluginHostError::QuotaExceeded(PluginQuota::RpcBytes))
    );
}

/// Holds sixty-four calls concurrently and rejects the sixty-fifth without blocking.
#[test]
fn default_inflight_quota_caps_active_requests_at_64() {
    let (started, receiver) = mpsc::channel();
    let transport = Arc::new(BlockingTransport {
        started,
        cancellations: AtomicUsize::new(0),
    });
    let host = PluginHost::new(
        identity(),
        [GrantCapability::EditorRead],
        Arc::clone(&transport) as Arc<dyn PluginRpcTransport>,
    );
    let workers = (0..64_u128)
        .map(|index| {
            let worker_host = host.clone();
            std::thread::Builder::new()
                .name(format!("wp31-inflight-quota-worker-{index}"))
                .spawn(move || {
                    worker_host.execute(PluginRpcRequest::new(
                        RequestId::new(10_000 + index),
                        GrantCapability::EditorRead,
                        vec![],
                    ))
                })
                .unwrap_or_else(|error| panic!("failed to spawn in-flight quota worker: {error}"))
        })
        .collect::<Vec<_>>();
    for _ in 0..64 {
        must(receiver.recv_timeout(Duration::from_secs(3)));
    }
    assert_eq!(
        host.execute(PluginRpcRequest::new(
            RequestId::new(20_000),
            GrantCapability::EditorRead,
            vec![],
        )),
        Err(PluginHostError::QuotaExceeded(PluginQuota::InFlight))
    );
    host.revoke(GrantCapability::EditorRead);
    for worker in workers {
        assert_eq!(
            must(worker.join()),
            Err(PluginHostError::Grant(GrantError::Revoked))
        );
    }
}

/// Verifies audit records retain identity and numeric metadata but no caller payload strings.
#[test]
fn redacted_audit_contains_no_document_terminal_or_secret_payloads() {
    let host = planned_host(
        [
            GrantCapability::EditorRead,
            GrantCapability::TerminalSend,
            GrantCapability::NetworkHttp,
        ],
        None,
        0,
    );
    for (request_id, capability, payload) in [
        (
            60,
            GrantCapability::EditorRead,
            b"document-body-secret".to_vec(),
        ),
        (
            61,
            GrantCapability::TerminalSend,
            b"terminal-payload-secret".to_vec(),
        ),
        (62, GrantCapability::NetworkHttp, b"secret-token".to_vec()),
    ] {
        must(host.execute(PluginRpcRequest::new(
            RequestId::new(request_id),
            capability,
            payload,
        )));
    }
    let rendered = format!("{:?}", host.audit_records());
    for secret in [
        "document-body-secret",
        "terminal-payload-secret",
        "secret-token",
    ] {
        assert!(!rendered.contains(secret));
    }
    let records = host.audit_records();
    assert!(records.iter().any(|record| {
        record.boundary() == Some(GrantBoundary::Execution)
            && record.outcome() == kode_core::services::AuditOutcome::Allowed
            && record.identity().install_id == 23
    }));
}

/// Faults a stalled in-process extension after the frozen five-second heartbeat deadline.
#[test]
fn in_process_transport_enforces_five_second_heartbeat_deadline() {
    let (transport, _peer) = InProcessDuplexTransport::pair();
    let host = PluginHost::new(
        identity(),
        [GrantCapability::EditorRead],
        Arc::new(transport),
    );
    let result = host.execute(PluginRpcRequest::new(
        RequestId::new(80),
        GrantCapability::EditorRead,
        vec![],
    ));
    assert_eq!(result, Err(PluginHostError::HeartbeatTimeout));
    assert!(!host.is_active());
}

/// Uses the public in-process duplex path and matches the response to its request id.
#[test]
fn in_process_duplex_transport_round_trips_rpc() {
    let (transport, peer) = InProcessDuplexTransport::pair();
    let host = PluginHost::new(
        identity(),
        [GrantCapability::EditorRead],
        Arc::new(transport),
    );
    let peer_thread = std::thread::Builder::new()
        .name("wp31-in-process-duplex-peer".to_owned())
        .spawn(move || {
            let call = must(peer.receive_timeout(Duration::from_secs(2)));
            assert_eq!(call.request().payload(), b"duplex-payload");
            let response =
                PluginRpcResponse::success(call.request().request_id(), b"duplex-result".to_vec());
            must(call.respond(response));
        })
        .unwrap_or_else(|error| panic!("failed to spawn in-process duplex peer: {error}"));
    let response = must(host.execute(PluginRpcRequest::new(
        RequestId::new(70),
        GrantCapability::EditorRead,
        b"duplex-payload".to_vec(),
    )));
    assert_eq!(response.status(), PluginRpcStatus::Success);
    assert_eq!(response.payload(), b"duplex-result");
    must(peer_thread.join());
}
