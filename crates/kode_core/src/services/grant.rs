// @author kongweiguang
#![deny(unsafe_code)]

//! Identity-bound application capabilities with execution and commit checks.

use std::collections::BTreeMap;

use super::identity::ExtensionId;
use crate::WorkspaceId;

/// One of the 18 frozen application-level extension capability families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GrantCapability {
    /// Read bounded document snapshots and slices.
    EditorRead,
    /// Submit revision-checked grouped edits.
    EditorEdit,
    /// Publish bounded editor decorations.
    EditorDecorations,
    /// Enumerate and read authorized workspace resources.
    WorkspaceFsRead,
    /// Create or modify authorized workspace resources.
    WorkspaceFsWrite,
    /// Register namespaced extension commands.
    CommandsRegister,
    /// Execute a host command while retaining caller authority.
    CommandsExecute,
    /// Contribute a host-rendered panel.
    UiPanel,
    /// Contribute a bounded status entry.
    UiStatusbar,
    /// Request a host-owned modal interaction.
    UiModal,
    /// Publish rate-limited notifications.
    UiNotification,
    /// Provide stamped language analysis.
    LanguageProvider,
    /// Register an executable language server descriptor.
    LspRegister,
    /// Publish owned diagnostic sets.
    DiagnosticsPublish,
    /// Spawn an authorized terminal session.
    TerminalSpawn,
    /// Send input to an owned terminal session.
    TerminalSend,
    /// Spawn an authorized helper process.
    ProcessSpawn,
    /// Make an authorized HTTP request.
    NetworkHttp,
}

impl GrantCapability {
    /// Enumerates every frozen capability exactly once in stable protocol order.
    pub const ALL: [Self; 18] = [
        Self::EditorRead,
        Self::EditorEdit,
        Self::EditorDecorations,
        Self::WorkspaceFsRead,
        Self::WorkspaceFsWrite,
        Self::CommandsRegister,
        Self::CommandsExecute,
        Self::UiPanel,
        Self::UiStatusbar,
        Self::UiModal,
        Self::UiNotification,
        Self::LanguageProvider,
        Self::LspRegister,
        Self::DiagnosticsPublish,
        Self::TerminalSpawn,
        Self::TerminalSend,
        Self::ProcessSpawn,
        Self::NetworkHttp,
    ];
}

/// Install and resource identity to which a grant set is bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionGrantIdentity {
    /// Stable extension identity.
    pub extension_id: ExtensionId,
    /// Host install identity; reinstalling creates a new value.
    pub install_id: u64,
    /// Exact artifact identity, such as a content digest encoded by the installer.
    pub artifact_id: String,
    /// Workspace scope; `None` represents a user-wide grant.
    pub workspace_id: Option<WorkspaceId>,
}

/// Boundary where a capability must be checked again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantBoundary {
    /// Check immediately before an operation begins.
    Execution,
    /// Check again before an operation publishes or commits effects.
    Commit,
}

/// Stored authorization state for one capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantState {
    /// The bound identity may use this capability.
    Allowed,
    /// The bound identity was explicitly denied this capability.
    Denied,
    /// A prior grant was revoked and remains auditable as revoked.
    Revoked,
}

/// Authorization failure with explicit stale, denied, and revoked outcomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantError {
    /// Request identity does not match install, workspace, or artifact binding.
    StaleIdentity,
    /// No grant exists or the capability was explicitly denied.
    Denied,
    /// The capability was explicitly revoked.
    Revoked,
}

/// Capability decisions bound to one exact installed artifact and workspace identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionGrantSet {
    identity: ExtensionGrantIdentity,
    grants: BTreeMap<GrantCapability, GrantState>,
}

impl ExtensionGrantSet {
    /// Creates an empty grant set bound to the supplied installation identity.
    #[must_use]
    pub fn new(identity: ExtensionGrantIdentity) -> Self {
        Self {
            identity,
            grants: BTreeMap::new(),
        }
    }

    /// Returns the exact identity to which all decisions are bound.
    #[must_use]
    pub fn identity(&self) -> &ExtensionGrantIdentity {
        &self.identity
    }

    /// Allows one capability for the bound extension, installation, artifact, and workspace.
    pub fn allow(&mut self, capability: GrantCapability) {
        self.grants.insert(capability, GrantState::Allowed);
    }

    /// Explicitly denies one capability for the bound identity.
    pub fn deny(&mut self, capability: GrantCapability) {
        self.grants.insert(capability, GrantState::Denied);
    }

    /// Revokes one capability while retaining a revoked marker for deterministic checks.
    pub fn revoke(&mut self, capability: GrantCapability) {
        self.grants.insert(capability, GrantState::Revoked);
    }

    /// Checks exact identity and capability state at either side-effect boundary.
    pub fn check(
        &self,
        request_identity: &ExtensionGrantIdentity,
        capability: GrantCapability,
        _boundary: GrantBoundary,
    ) -> Result<(), GrantError> {
        if request_identity != &self.identity {
            return Err(GrantError::StaleIdentity);
        }
        match self.grants.get(&capability) {
            Some(GrantState::Allowed) => Ok(()),
            Some(GrantState::Revoked) => Err(GrantError::Revoked),
            Some(GrantState::Denied) | None => Err(GrantError::Denied),
        }
    }

    /// Returns all capability decisions in stable capability order.
    #[must_use]
    pub fn states(&self) -> &BTreeMap<GrantCapability, GrantState> {
        &self.grants
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates a fixed install identity for capability boundary tests.
    fn identity() -> ExtensionGrantIdentity {
        ExtensionGrantIdentity {
            extension_id: ExtensionId::new(8),
            install_id: 12,
            artifact_id: "sha256:abc".to_owned(),
            workspace_id: Some(WorkspaceId::new(4)),
        }
    }

    /// Confirms all capability variants support allow, deny, revoke, and both checks.
    #[test]
    fn all_frozen_capabilities_check_at_execution_and_commit() {
        assert_eq!(GrantCapability::ALL.len(), 18);
        let identity = identity();
        let mut grants = ExtensionGrantSet::new(identity.clone());
        for capability in GrantCapability::ALL {
            grants.allow(capability);
            assert!(
                grants
                    .check(&identity, capability, GrantBoundary::Execution)
                    .is_ok()
            );
            assert!(
                grants
                    .check(&identity, capability, GrantBoundary::Commit)
                    .is_ok()
            );
            grants.deny(capability);
            assert_eq!(
                grants.check(&identity, capability, GrantBoundary::Execution),
                Err(GrantError::Denied)
            );
            grants.allow(capability);
            grants.revoke(capability);
            assert_eq!(
                grants.check(&identity, capability, GrantBoundary::Commit),
                Err(GrantError::Revoked)
            );
        }
        let mut stale = identity;
        stale.install_id += 1;
        assert_eq!(
            grants.check(
                &stale,
                GrantCapability::EditorRead,
                GrantBoundary::Execution
            ),
            Err(GrantError::StaleIdentity)
        );
    }
}
