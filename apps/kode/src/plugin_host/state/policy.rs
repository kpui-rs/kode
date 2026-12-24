// @author kongweiguang

//! Shared authorization, panel, quota, restart, and audit invariants.

use std::sync::{Mutex, MutexGuard};

use kode_core::services::{
    AuditAction, AuditOutcome, ExtensionGrantIdentity, ExtensionSessionError, GrantBoundary,
    GrantCapability, GrantError, ProcessError,
};

use super::super::audit::{self, PluginAuditRecord};
use super::super::error::{PluginHostError, PluginQuota};
use super::super::panel::{self, PluginPanelSlot};
use super::super::rpc::{PluginRpcRequest, PluginRpcResponse};
use super::HostState;

/// Checks one exact identity-bound grant and audits its redacted boundary outcome.
pub(super) fn check_and_audit(
    state: &mut HostState,
    capability: GrantCapability,
    boundary: GrantBoundary,
    resource_id: Option<u64>,
) -> Result<(), PluginHostError> {
    match state.grants.check(&state.identity, capability, boundary) {
        Ok(()) => {
            record_event(
                state,
                Some(capability),
                Some(boundary),
                action_for_boundary(boundary),
                AuditOutcome::Allowed,
                resource_id,
            );
            Ok(())
        }
        Err(error) => Err(record_grant_denial(
            state,
            capability,
            boundary,
            resource_id,
            error,
        )),
    }
}

/// Resolves a canceled request using the exact current commit-boundary grant state.
pub(super) fn cancelled_commit(
    state: &mut HostState,
    request: &PluginRpcRequest,
) -> PluginHostError {
    match check_and_audit(
        state,
        request.capability(),
        GrantBoundary::Commit,
        request.resource_id(),
    ) {
        Ok(()) => PluginHostError::Cancelled,
        Err(error) => error,
    }
}

/// Records one denied or revoked capability decision and returns its typed host error.
fn record_grant_denial(
    state: &mut HostState,
    capability: GrantCapability,
    boundary: GrantBoundary,
    resource_id: Option<u64>,
    error: GrantError,
) -> PluginHostError {
    record_event(
        state,
        Some(capability),
        Some(boundary),
        action_for_boundary(boundary),
        if error == GrantError::Revoked {
            AuditOutcome::Revoked
        } else {
            AuditOutcome::Rejected
        },
        resource_id,
    );
    error.into()
}

/// Chooses the stable frozen audit action for either capability boundary.
fn action_for_boundary(boundary: GrantBoundary) -> AuditAction {
    match boundary {
        GrantBoundary::Execution => AuditAction::CapabilityExecution,
        GrantBoundary::Commit => AuditAction::CapabilityCommit,
    }
}

/// Records an application effect rejection without storing provider-controlled data.
pub(super) fn record_rejection(
    state: &mut HostState,
    request: &PluginRpcRequest,
    outcome: AuditOutcome,
) {
    record_event(
        state,
        Some(request.capability()),
        Some(GrantBoundary::Commit),
        AuditAction::CapabilityCommit,
        outcome,
        request.resource_id(),
    );
}

/// Enforces cumulative document contribution and read-byte limits without reading payload text.
pub(super) fn enforce_response_quota(
    state: &HostState,
    request: &PluginRpcRequest,
    response: &PluginRpcResponse,
) -> Result<(), PluginHostError> {
    match request.capability() {
        GrantCapability::EditorRead
            if response.payload().len() > state.session.quotas().read_bytes =>
        {
            Err(PluginHostError::QuotaExceeded(
                PluginQuota::DocumentReadBytes,
            ))
        }
        GrantCapability::EditorDecorations => {
            let document_id = request
                .resource_id()
                .ok_or(PluginHostError::ProtocolViolation)?;
            let current = state
                .decorations_by_document
                .get(&document_id)
                .copied()
                .unwrap_or(0);
            let next = current.checked_add(response.item_count() as usize).ok_or(
                PluginHostError::QuotaExceeded(PluginQuota::DecorationsPerDocument),
            )?;
            if next > state.session.quotas().decorations_per_document {
                Err(PluginHostError::QuotaExceeded(
                    PluginQuota::DecorationsPerDocument,
                ))
            } else {
                Ok(())
            }
        }
        GrantCapability::DiagnosticsPublish => {
            let document_id = request
                .resource_id()
                .ok_or(PluginHostError::ProtocolViolation)?;
            let current = state
                .diagnostics_by_document
                .get(&document_id)
                .copied()
                .unwrap_or(0);
            let next = current.checked_add(response.item_count() as usize).ok_or(
                PluginHostError::QuotaExceeded(PluginQuota::DiagnosticsPerDocument),
            )?;
            if next > state.session.quotas().diagnostics_per_document {
                Err(PluginHostError::QuotaExceeded(
                    PluginQuota::DiagnosticsPerDocument,
                ))
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

/// Stores one accepted cumulative decoration or diagnostic count for its document id.
pub(super) fn record_contribution_count(
    state: &mut HostState,
    request: &PluginRpcRequest,
    response: &PluginRpcResponse,
) {
    let Some(document_id) = request.resource_id() else {
        return;
    };
    let contributions = match request.capability() {
        GrantCapability::EditorDecorations => &mut state.decorations_by_document,
        GrantCapability::DiagnosticsPublish => &mut state.diagnostics_by_document,
        _ => return,
    };
    let current = contributions.get(&document_id).copied().unwrap_or(0);
    contributions.insert(
        document_id,
        current.saturating_add(response.item_count() as usize),
    );
}

/// Validates a panel frame and updates memory only after KPUI returns a trusted token.
pub(super) fn publish_panel(
    state: &mut HostState,
    request: &PluginRpcRequest,
    response: &PluginRpcResponse,
) -> Result<(), PluginHostError> {
    let value = request.request_id().raw();
    let slot_id = request
        .resource_id()
        .unwrap_or(value as u64 ^ (value >> 64) as u64);
    let (exists, previous_bytes, base_revision) = match state.panels.get(&slot_id) {
        Some(slot) => (true, slot.encoded_bytes(), slot.committed_revision()),
        None => (false, 0, state.panel_base_revision),
    };
    if !exists && state.panels.len() >= state.session.quotas().panels {
        return Err(PluginHostError::QuotaExceeded(
            PluginQuota::PanelsPerExtension,
        ));
    }
    let frame = panel::validate_panel(
        response.payload(),
        state.session.generation(),
        base_revision,
        state.panel_policy,
    )?;
    let next_bytes = state
        .retained_panel_bytes
        .saturating_sub(previous_bytes)
        .saturating_sub(state.last_snapshot_bytes)
        .checked_add(response.payload().len())
        .and_then(|bytes| bytes.checked_add(response.payload().len()))
        .ok_or(PluginHostError::QuotaExceeded(PluginQuota::SoftMemory))?;
    if next_bytes > state.session.quotas().soft_memory_bytes {
        return Err(PluginHostError::QuotaExceeded(PluginQuota::SoftMemory));
    }
    state.retained_panel_bytes = next_bytes;
    state.last_snapshot_bytes = response.payload().len();
    state
        .session
        .retain_valid_snapshot(std::sync::Arc::from(response.payload().to_vec()));
    state.panels.insert(
        slot_id,
        PluginPanelSlot::new(slot_id, response.payload().len(), frame),
    );
    Ok(())
}

/// Appends a frozen service event with exact identity and numeric-only metadata.
pub(super) fn record_event(
    state: &mut HostState,
    capability: Option<GrantCapability>,
    boundary: Option<GrantBoundary>,
    action: AuditAction,
    outcome: AuditOutcome,
    resource_id: Option<u64>,
) {
    let event: PluginAuditRecord = audit::record(
        &state.identity,
        capability,
        boundary,
        action,
        outcome,
        resource_id,
        state.session.generation(),
    );
    state.audit.push(event);
}

/// Maps the frozen session restart counter to a stable host quota result.
pub(super) fn map_restart(error: ExtensionSessionError) -> PluginHostError {
    match error {
        ExtensionSessionError::RestartLimit => {
            PluginHostError::QuotaExceeded(PluginQuota::RestartBudget)
        }
        ExtensionSessionError::GenerationExhausted => PluginHostError::SessionUnavailable,
    }
}

/// Maps a process restart denial into the same default three-per-minute quota.
pub(super) fn map_transport_restart(error: PluginHostError) -> PluginHostError {
    match error {
        PluginHostError::Process(ProcessError::PolicyRejected) => {
            PluginHostError::QuotaExceeded(PluginQuota::RestartBudget)
        }
        other => other,
    }
}

/// Compares installation scope while allowing an artifact digest to change.
pub(super) fn same_install_scope(
    current: &ExtensionGrantIdentity,
    next: &ExtensionGrantIdentity,
) -> bool {
    current.extension_id == next.extension_id
        && current.install_id == next.install_id
        && current.workspace_id == next.workspace_id
}

/// Locks shared state and recovers it after a transport or peer thread panic.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
