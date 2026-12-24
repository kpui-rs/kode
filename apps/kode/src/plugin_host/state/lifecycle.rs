// @author kongweiguang

//! Transport lifecycle, request execution, commit, and upgrade transitions.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use kode_core::services::{
    AuditAction, AuditOutcome, ExtensionGrantIdentity, ExtensionGrantSet, ExtensionSessionState,
    GrantBoundary, GrantCapability,
};

use super::policy::{
    cancelled_commit as cancellation_error, check_and_audit, lock, map_restart,
    map_transport_restart, publish_panel, record_contribution_count, record_event,
    record_rejection, same_install_scope,
};
use super::{ActiveRequest, InFlightGuard, PendingRequest, PluginHost};
use crate::plugin_host::error::{PluginHostError, PluginQuota};
use crate::plugin_host::rpc::{PluginRpcRequest, PluginRpcResponse, PluginRpcStatus};
use crate::plugin_host::transport::CancellationToken;

impl PluginHost {
    /// Upgrades an artifact only after new requested capabilities receive explicit consent.
    pub fn approve_upgrade(
        &self,
        new_identity: ExtensionGrantIdentity,
        requested: impl IntoIterator<Item = GrantCapability>,
        reconsented: bool,
    ) -> Result<(), PluginHostError> {
        let requested = requested.into_iter().collect::<BTreeSet<_>>();
        {
            let mut state = lock(&self.state);
            if !same_install_scope(&state.identity, &new_identity) {
                return Err(PluginHostError::InvalidUpgradeIdentity);
            }
            if !state.active.is_empty() {
                return Err(PluginHostError::SessionUnavailable);
            }
            let added = requested
                .difference(&state.approved)
                .copied()
                .collect::<Vec<_>>();
            if !added.is_empty() && !reconsented {
                return Err(PluginHostError::ReconsentRequired(added));
            }
            state.session.restart(Instant::now()).map_err(map_restart)?;
            let mut grants = ExtensionGrantSet::new(new_identity.clone());
            for capability in GrantCapability::ALL {
                if requested.contains(&capability) {
                    grants.allow(capability);
                } else {
                    grants.deny(capability);
                }
            }
            state.identity = new_identity;
            state.grants = grants;
            state.approved = requested;
            record_event(
                &mut state,
                None,
                None,
                AuditAction::SessionStateChange,
                AuditOutcome::Allowed,
                None,
            );
        }
        if let Err(error) = self.transport.restart() {
            self.fault_session();
            return Err(map_transport_restart(error));
        }
        Ok(())
    }

    /// Restarts one faulted extension generation while retaining validated workbench panels.
    pub fn restart(&self) -> Result<u32, PluginHostError> {
        let generation = {
            let mut state = lock(&self.state);
            if !state.active.is_empty() {
                return Err(PluginHostError::SessionUnavailable);
            }
            state.session.restart(Instant::now()).map_err(map_restart)?
        };
        if let Err(error) = self.transport.restart() {
            self.fault_session();
            return Err(map_transport_restart(error));
        }
        let mut state = lock(&self.state);
        state.session.heartbeat(Instant::now());
        record_event(
            &mut state,
            None,
            None,
            AuditAction::SessionStateChange,
            AuditOutcome::Allowed,
            None,
        );
        Ok(generation)
    }

    /// Checks process liveness and applies the deadline only while a request is in flight.
    pub fn check_heartbeat(&self) -> Result<(), PluginHostError> {
        if !self.transport.is_alive() {
            self.fault_session();
            return Err(PluginHostError::TransportClosed);
        }
        let has_active_request = !lock(&self.state).active.is_empty();
        let timeout = std::time::Duration::from_millis(self.quotas().heartbeat_timeout_ms);
        if has_active_request
            && self
                .transport
                .heartbeat_age()
                .is_some_and(|age| age > timeout)
        {
            self.fault_session();
            return Err(PluginHostError::HeartbeatTimeout);
        }
        Ok(())
    }

    /// Registers a request after byte, concurrency, session, and execution checks pass.
    pub(super) fn begin_request(
        &self,
        request: &PluginRpcRequest,
    ) -> Result<PendingRequest, PluginHostError> {
        let mut state = lock(&self.state);
        let quotas = state.session.quotas();
        if request.encoded_size() > quotas.rpc_bytes {
            return Err(PluginHostError::QuotaExceeded(PluginQuota::RpcBytes));
        }
        if state.active.len() >= quotas.in_flight {
            return Err(PluginHostError::QuotaExceeded(PluginQuota::InFlight));
        }
        if state.active.contains_key(&request.request_id()) {
            return Err(PluginHostError::ProtocolViolation);
        }
        if state.session.state() != ExtensionSessionState::Active {
            return Err(PluginHostError::SessionUnavailable);
        }
        check_and_audit(
            &mut state,
            request.capability(),
            GrantBoundary::Execution,
            request.resource_id(),
        )?;
        let cancellation = CancellationToken::new();
        state.active.insert(
            request.request_id(),
            ActiveRequest {
                capability: request.capability(),
                cancellation: cancellation.clone(),
            },
        );
        Ok(PendingRequest {
            cancellation,
            _guard: InFlightGuard {
                state: Arc::clone(&self.state),
                request_id: request.request_id(),
            },
        })
    }

    /// Rechecks authorization and quota before publishing one transport response.
    pub(super) fn commit_response(
        &self,
        request: &PluginRpcRequest,
        response: PluginRpcResponse,
        cancellation: &CancellationToken,
    ) -> Result<PluginRpcResponse, PluginHostError> {
        let mut state = lock(&self.state);
        if response.request_id() != request.request_id() {
            return Err(PluginHostError::ProtocolViolation);
        }
        if cancellation.is_cancelled() {
            return Err(cancellation_error(&mut state, request));
        }
        check_and_audit(
            &mut state,
            request.capability(),
            GrantBoundary::Commit,
            request.resource_id(),
        )?;
        if response.encoded_size() > state.session.quotas().rpc_bytes {
            record_rejection(&mut state, request, AuditOutcome::Rejected);
            return Err(PluginHostError::QuotaExceeded(PluginQuota::RpcBytes));
        }
        if response.status() == PluginRpcStatus::Rejected {
            record_rejection(&mut state, request, AuditOutcome::Rejected);
            return Err(PluginHostError::PluginRejected);
        }
        if let Err(error) = super::policy::enforce_response_quota(&state, request, &response) {
            record_rejection(&mut state, request, AuditOutcome::Rejected);
            return Err(error);
        }
        record_contribution_count(&mut state, request, &response);
        if request.capability() == GrantCapability::UiPanel {
            if let Err(error) = publish_panel(&mut state, request, &response) {
                record_rejection(&mut state, request, AuditOutcome::Rejected);
                return Err(error);
            }
            record_event(
                &mut state,
                Some(GrantCapability::UiPanel),
                Some(GrantBoundary::Commit),
                AuditAction::ContributionPublication,
                AuditOutcome::Allowed,
                request.resource_id(),
            );
        }
        state.session.heartbeat(Instant::now());
        Ok(response)
    }

    /// Resolves canceled RPCs against the current grant state at the commit boundary.
    pub(super) fn cancelled_commit(&self, request: &PluginRpcRequest) -> PluginHostError {
        cancellation_error(&mut lock(&self.state), request)
    }

    /// Changes one grant and signals matching requests before any further commit can occur.
    pub(super) fn change_grant(&self, capability: GrantCapability, revoke: bool) {
        let ids = {
            let mut state = lock(&self.state);
            if revoke {
                state.grants.revoke(capability);
            } else {
                state.grants.deny(capability);
            }
            state.approved.remove(&capability);
            let ids = state
                .active
                .iter()
                .filter_map(|(request_id, active)| {
                    if active.capability == capability {
                        active.cancellation.cancel();
                        Some(*request_id)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            record_event(
                &mut state,
                Some(capability),
                Some(GrantBoundary::Commit),
                AuditAction::CapabilityCommit,
                if revoke {
                    AuditOutcome::Revoked
                } else {
                    AuditOutcome::Rejected
                },
                None,
            );
            ids
        };
        for request_id in ids {
            self.transport.cancel(request_id);
        }
    }

    /// Marks this extension generation faulted while preserving its committed panel slots.
    pub(super) fn fault_session(&self) {
        let mut state = lock(&self.state);
        state.session.fault();
        record_event(
            &mut state,
            None,
            None,
            AuditAction::SessionStateChange,
            AuditOutcome::Rejected,
            None,
        );
    }
}

impl Drop for InFlightGuard {
    /// Releases the in-flight quota slot on every success, error, and cancellation path.
    fn drop(&mut self) {
        lock(&self.state).active.remove(&self.request_id);
    }
}
