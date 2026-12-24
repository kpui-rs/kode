// @author kongweiguang

//! Redacted audit records that bind frozen events to exact install identity.

use kode_core::services::{
    AuditAction, AuditOutcome, ExtensionAuditEvent, ExtensionGrantIdentity, GrantBoundary,
    GrantCapability,
};

/// Safe numeric audit metadata with no caller-provided text or payload channel.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RedactedAuditMetadata {
    resource_id: Option<u64>,
    generation: u32,
}

impl RedactedAuditMetadata {
    /// Returns the optional numeric resource key.
    #[must_use]
    pub const fn resource_id(self) -> Option<u64> {
        self.resource_id
    }

    /// Returns the runtime generation associated with the event.
    #[must_use]
    pub const fn generation(self) -> u32 {
        self.generation
    }
}

/// Frozen service event plus the complete grant identity and checked boundary.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginAuditRecord {
    identity: ExtensionGrantIdentity,
    capability: Option<GrantCapability>,
    boundary: Option<GrantBoundary>,
    outcome: AuditOutcome,
    metadata: RedactedAuditMetadata,
    event: ExtensionAuditEvent,
}

impl PluginAuditRecord {
    /// Returns the exact extension, install, artifact, and workspace identity.
    #[must_use]
    pub fn identity(&self) -> &ExtensionGrantIdentity {
        &self.identity
    }

    /// Returns the optional frozen capability checked for this event.
    #[must_use]
    pub const fn capability(&self) -> Option<GrantCapability> {
        self.capability
    }

    /// Returns the execution or commit boundary, when the event checked one.
    #[must_use]
    pub const fn boundary(&self) -> Option<GrantBoundary> {
        self.boundary
    }

    /// Returns the coarse redacted outcome.
    #[must_use]
    pub const fn outcome(&self) -> AuditOutcome {
        self.outcome
    }

    /// Returns numeric metadata that cannot contain document or terminal contents.
    #[must_use]
    pub const fn metadata(&self) -> RedactedAuditMetadata {
        self.metadata
    }

    /// Returns the shared frozen service event emitted for MCP inspection.
    #[must_use]
    pub const fn event(&self) -> &ExtensionAuditEvent {
        &self.event
    }
}

/// Builds the frozen service event and its application-level identity envelope.
pub(crate) fn record(
    identity: &ExtensionGrantIdentity,
    capability: Option<GrantCapability>,
    boundary: Option<GrantBoundary>,
    action: AuditAction,
    outcome: AuditOutcome,
    resource_id: Option<u64>,
    generation: u32,
) -> PluginAuditRecord {
    PluginAuditRecord {
        identity: identity.clone(),
        capability,
        boundary,
        outcome,
        metadata: RedactedAuditMetadata {
            resource_id,
            generation,
        },
        event: ExtensionAuditEvent::new(
            identity.extension_id,
            capability,
            action,
            outcome,
            resource_id,
            generation,
        ),
    }
}
