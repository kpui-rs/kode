// @author kongweiguang

//! Public extension host API and immutable request-operation boundaries.

mod lifecycle;
mod policy;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use kode_core::services::{
    AuditOutcome, EditOutcome, EditRequestLedger, EditTransaction, ExtensionGrantIdentity,
    ExtensionGrantSet, ExtensionQuotas, ExtensionSession, ExtensionSessionState, GrantBoundary,
    GrantCapability, ProcessSpec, RequestId,
};
use kpui::ext::CapabilityPolicy;

use super::audit::PluginAuditRecord;
use super::error::PluginHostError;
use super::panel::PluginPanelSlot;
use super::rpc::{PluginRpcRequest, PluginRpcResponse};
use super::transport::{CancellationToken, PluginRpcTransport, StdioSubprocessTransport};
use policy::{check_and_audit, record_rejection};

/// One extension runtime with double-boundary grants and bounded retained contributions.
#[derive(Clone, Debug)]
pub struct PluginHost {
    pub(super) state: Arc<Mutex<HostState>>,
    pub(super) transport: Arc<dyn PluginRpcTransport>,
}

/// Mutable session state owned by one extension identity and one runtime generation.
#[derive(Debug)]
pub(super) struct HostState {
    pub(super) identity: ExtensionGrantIdentity,
    pub(super) grants: ExtensionGrantSet,
    pub(super) approved: BTreeSet<GrantCapability>,
    pub(super) session: ExtensionSession,
    pub(super) active: BTreeMap<RequestId, ActiveRequest>,
    pub(super) edits: EditRequestLedger,
    pub(super) panels: BTreeMap<u64, PluginPanelSlot>,
    pub(super) panel_base_revision: u64,
    pub(super) panel_policy: CapabilityPolicy,
    pub(super) retained_panel_bytes: usize,
    pub(super) last_snapshot_bytes: usize,
    pub(super) decorations_by_document: BTreeMap<u64, usize>,
    pub(super) diagnostics_by_document: BTreeMap<u64, usize>,
    pub(super) audit: Vec<PluginAuditRecord>,
}

/// Cancellation handle retained in the active request table.
#[derive(Clone, Debug)]
pub(super) struct ActiveRequest {
    pub(super) capability: GrantCapability,
    pub(super) cancellation: CancellationToken,
}

/// Releases one active slot after transport or commit returns.
pub(super) struct InFlightGuard {
    pub(super) state: Arc<Mutex<HostState>>,
    pub(super) request_id: RequestId,
}

/// Request token and in-flight slot whose drop is unconditional on success or failure.
pub(super) struct PendingRequest {
    pub(super) cancellation: CancellationToken,
    pub(super) _guard: InFlightGuard,
}

impl PluginHost {
    /// Creates a host with exactly the supplied approved capabilities and a shared transport.
    pub fn new(
        identity: ExtensionGrantIdentity,
        approved: impl IntoIterator<Item = GrantCapability>,
        transport: Arc<dyn PluginRpcTransport>,
    ) -> Self {
        let approved = approved.into_iter().collect::<BTreeSet<_>>();
        let mut grants = ExtensionGrantSet::new(identity.clone());
        for capability in GrantCapability::ALL {
            if approved.contains(&capability) {
                grants.allow(capability);
            } else {
                grants.deny(capability);
            }
        }
        Self {
            state: Arc::new(Mutex::new(HostState {
                identity,
                grants,
                approved,
                session: ExtensionSession::default(),
                active: BTreeMap::new(),
                edits: EditRequestLedger::default(),
                panels: BTreeMap::new(),
                panel_base_revision: 0,
                panel_policy: CapabilityPolicy::new(),
                retained_panel_bytes: 0,
                last_snapshot_bytes: 0,
                decorations_by_document: BTreeMap::new(),
                diagnostics_by_document: BTreeMap::new(),
                audit: Vec::new(),
            })),
            transport,
        }
    }

    /// Spawns the current single `kode` binary as the isolated reference plugin.
    pub fn spawn_reference_plugin(
        identity: ExtensionGrantIdentity,
        approved: impl IntoIterator<Item = GrantCapability>,
    ) -> Result<Self, PluginHostError> {
        let transport = Arc::new(StdioSubprocessTransport::spawn_reference_plugin()?);
        Ok(Self::new(identity, approved, transport))
    }

    /// Spawns one supervised process command and binds it to the supplied extension grants.
    pub fn spawn_process(
        identity: ExtensionGrantIdentity,
        approved: impl IntoIterator<Item = GrantCapability>,
        spec: ProcessSpec,
    ) -> Result<Self, PluginHostError> {
        let transport = Arc::new(StdioSubprocessTransport::spawn(spec)?);
        Ok(Self::new(identity, approved, transport))
    }

    /// Configures host-owned panel revision, style, and action-mask policy before publication.
    pub fn configure_panel_validation(&self, committed_revision: u64, policy: CapabilityPolicy) {
        let mut state = policy::lock(&self.state);
        state.panel_base_revision = committed_revision;
        state.panel_policy = policy;
    }

    /// Returns the exact installed identity currently bound to the host.
    #[must_use]
    pub fn identity(&self) -> ExtensionGrantIdentity {
        policy::lock(&self.state).identity.clone()
    }

    /// Returns the active session generation.
    #[must_use]
    pub fn generation(&self) -> u32 {
        policy::lock(&self.state).session.generation()
    }

    /// Returns a copy of the frozen default quotas for this extension session.
    #[must_use]
    pub fn quotas(&self) -> ExtensionQuotas {
        policy::lock(&self.state).session.quotas()
    }

    /// Returns whether the host session and its transport can currently accept RPC effects.
    #[must_use]
    pub fn is_active(&self) -> bool {
        let active = policy::lock(&self.state).session.state() == ExtensionSessionState::Active;
        active && self.transport.is_alive()
    }

    /// Checks one capability at the requested side-effect boundary and audits the decision.
    pub fn check_capability(
        &self,
        capability: GrantCapability,
        boundary: GrantBoundary,
    ) -> Result<(), PluginHostError> {
        check_and_audit(&mut policy::lock(&self.state), capability, boundary, None)
    }

    /// Approves one capability for the exact current artifact identity.
    pub fn approve(&self, capability: GrantCapability) {
        let mut state = policy::lock(&self.state);
        state.grants.allow(capability);
        state.approved.insert(capability);
    }

    /// Denies one capability and cancels matching in-flight operations before they can commit.
    pub fn deny(&self, capability: GrantCapability) {
        self.change_grant(capability, false);
    }

    /// Revokes one capability and cancels matching in-flight operations immediately.
    pub fn revoke(&self, capability: GrantCapability) {
        self.change_grant(capability, true);
    }

    /// Sends one request through the transport and rechecks authorization before commit.
    pub fn execute(&self, request: PluginRpcRequest) -> Result<PluginRpcResponse, PluginHostError> {
        let pending = self.begin_request(&request)?;
        let response = match self.transport.exchange(&request, &pending.cancellation) {
            Ok(response) => response,
            Err(_error) if pending.cancellation.is_cancelled() => {
                if !self.transport.is_alive() {
                    self.fault_session();
                }
                return Err(self.cancelled_commit(&request));
            }
            Err(error) => {
                self.fault_session();
                return Err(error);
            }
        };
        self.commit_response(&request, response, &pending.cancellation)
    }

    /// Applies one typed edit with the frozen idempotent ledger and both grant checks.
    pub fn apply_edit(
        &self,
        request: &PluginRpcRequest,
        transaction: &EditTransaction,
        snapshot: &kode_core::services::DocumentSnapshot,
    ) -> Result<EditOutcome, PluginHostError> {
        if request.capability() != GrantCapability::EditorEdit
            || request.request_id() != transaction.request_id()
        {
            return Err(PluginHostError::ProtocolViolation);
        }
        let pending = self.begin_request(request)?;
        let mut state = policy::lock(&self.state);
        if pending.cancellation.is_cancelled() {
            return Err(policy::cancelled_commit(&mut state, request));
        }
        check_and_audit(
            &mut state,
            GrantCapability::EditorEdit,
            GrantBoundary::Commit,
            request.resource_id(),
        )?;
        match transaction.apply(snapshot, &mut state.edits) {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                record_rejection(&mut state, request, AuditOutcome::Rejected);
                Err(error.into())
            }
        }
    }

    /// Returns an owned snapshot of redacted audit records for MCP inspection.
    #[must_use]
    pub fn audit_records(&self) -> Vec<PluginAuditRecord> {
        policy::lock(&self.state).audit.clone()
    }

    /// Returns a trusted panel slot by its numeric host-owned key.
    #[must_use]
    pub fn panel(&self, slot_id: u64) -> Option<PluginPanelSlot> {
        policy::lock(&self.state).panels.get(&slot_id).cloned()
    }

    /// Returns the last fully validated panel frame retained across an extension crash.
    #[must_use]
    pub fn last_valid_panel_snapshot(&self) -> Option<Arc<[u8]>> {
        policy::lock(&self.state)
            .session
            .last_valid_snapshot()
            .cloned()
    }

    /// Returns the count of retained validated panel slots.
    #[must_use]
    pub fn panel_count(&self) -> usize {
        policy::lock(&self.state).panels.len()
    }
}
