// @author kongweiguang
#![deny(unsafe_code)]

//! Redacted extension audit records built only from safe typed metadata.

use super::grant::GrantCapability;
use super::identity::ExtensionId;

/// Safe event category recorded by the extension host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditAction {
    /// A capability decision was checked before execution.
    CapabilityExecution,
    /// A capability decision was checked before committing effects.
    CapabilityCommit,
    /// A session entered a faulted or isolated state.
    SessionStateChange,
    /// A contribution generation was published or rejected.
    ContributionPublication,
}

/// Coarse result code with no provider-controlled message or payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditOutcome {
    /// The host operation was allowed or published.
    Allowed,
    /// The host operation was denied or rejected.
    Rejected,
    /// A prior grant was revoked.
    Revoked,
}

/// A redacted audit record that cannot contain document text, terminal data, or secrets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionAuditEvent {
    /// Stable extension id safe for host diagnostics.
    pub extension_id: ExtensionId,
    /// Optional frozen capability family involved in the event.
    pub capability: Option<GrantCapability>,
    /// Host-defined event category.
    pub action: AuditAction,
    /// Coarse host result.
    pub outcome: AuditOutcome,
    /// Numeric resource identity; no path or content is retained.
    pub resource_id: Option<u64>,
    /// Runtime generation associated with the event.
    pub generation: u32,
}

impl ExtensionAuditEvent {
    /// Creates an audit event from redacted fields only.
    #[must_use]
    pub const fn new(
        extension_id: ExtensionId,
        capability: Option<GrantCapability>,
        action: AuditAction,
        outcome: AuditOutcome,
        resource_id: Option<u64>,
        generation: u32,
    ) -> Self {
        Self {
            extension_id,
            capability,
            action,
            outcome,
            resource_id,
            generation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms audit formatting exposes only typed metadata and no caller payload channel.
    #[test]
    fn audit_event_is_redacted_by_construction() {
        let event = ExtensionAuditEvent::new(
            ExtensionId::new(2),
            Some(GrantCapability::EditorRead),
            AuditAction::CapabilityExecution,
            AuditOutcome::Allowed,
            Some(7),
            3,
        );
        let rendered = format!("{event:?}");
        assert!(!rendered.contains("document text"));
        assert!(!rendered.contains("terminal payload"));
        assert!(!rendered.contains("secret-token"));
        assert!(rendered.contains("EditorRead"));
    }
}
