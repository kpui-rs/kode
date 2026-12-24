// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical restricted settings and execution-point capability authorization.

use std::fmt;

use crate::services::WorkspaceTrust;

/// Settings and capability families that require explicit workspace trust.
///
/// A trailing `*` denotes a prefix family; the other entries also cover their dotted children.
pub const RESTRICTED_KEYS: &[&str] = &[
    "terminal.shell",
    "lsp.*",
    "formatter.*",
    "tasks.*",
    "git.path",
    "git.hooks",
    "plugins.autoActivate",
    "preview.externalViewer",
];

/// Alias emphasizing that these keys are filtered during config resolution.
pub const RESTRICTED_SETTING_KEYS: &[&str] = RESTRICTED_KEYS;
/// Alias emphasizing that the same policy guards execution capabilities.
pub const RESTRICTED_CAPABILITY_KEYS: &[&str] = RESTRICTED_KEYS;

/// Returns whether a setting or capability belongs to the restricted trust boundary.
#[must_use]
pub fn is_restricted_key(key: &str) -> bool {
    RESTRICTED_KEYS.iter().any(|restricted| {
        if let Some(prefix) = restricted.strip_suffix('*') {
            key.starts_with(prefix) || key == prefix.trim_end_matches('.')
        } else {
            key == *restricted
                || key
                    .strip_prefix(*restricted)
                    .is_some_and(|suffix| suffix.starts_with('.'))
        }
    })
}

/// Applies the canonical policy to a configuration key.
#[must_use]
pub fn is_restricted_setting(key: &str) -> bool {
    is_restricted_key(key)
}

/// Applies the canonical policy to an execution capability.
#[must_use]
pub fn is_restricted_capability(capability: &str) -> bool {
    is_restricted_key(capability)
}

/// Returns whether a key is safe to resolve while its workspace is untrusted.
#[must_use]
pub fn is_allowed_in_untrusted_workspace(key: &str) -> bool {
    !is_restricted_setting(key)
}

/// Authorization failure at an execution boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CapabilityAuthorizationError {
    /// The capability is restricted and the workspace is not explicitly trusted.
    WorkspaceTrustRequired,
}

impl fmt::Display for CapabilityAuthorizationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WorkspaceTrustRequired => {
                formatter.write_str("workspace trust is required for this capability")
            }
        }
    }
}

impl std::error::Error for CapabilityAuthorizationError {}

/// Checks a capability against the current explicit trust decision without executing it.
pub fn authorize_capability(
    capability: &str,
    trust: WorkspaceTrust,
) -> Result<(), CapabilityAuthorizationError> {
    if trust == WorkspaceTrust::Untrusted && is_restricted_capability(capability) {
        Err(CapabilityAuthorizationError::WorkspaceTrustRequired)
    } else {
        Ok(())
    }
}

/// Variant with the trust argument first for host adapters that use that calling convention.
pub fn authorize_capability_for(
    trust: WorkspaceTrust,
    capability: &str,
) -> Result<(), CapabilityAuthorizationError> {
    authorize_capability(capability, trust)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricted_families_cover_exact_keys_and_dotted_children() {
        for key in [
            "terminal.shell",
            "lsp.rust",
            "formatter.rustfmt",
            "tasks.build",
            "git.path",
            "git.hooks.preCommit",
            "plugins.autoActivate",
            "preview.externalViewer",
        ] {
            assert!(is_restricted_key(key), "{key} must be restricted");
        }
        assert!(!is_restricted_key("editor.fontSize"));
        assert!(!is_restricted_key("terminal.confirmClose"));
    }

    #[test]
    fn execution_check_blocks_only_restricted_capabilities_when_untrusted() {
        assert_eq!(
            authorize_capability("terminal.shell", WorkspaceTrust::Untrusted),
            Err(CapabilityAuthorizationError::WorkspaceTrustRequired)
        );
        assert_eq!(
            authorize_capability("editor.fontSize", WorkspaceTrust::Untrusted),
            Ok(())
        );
        assert_eq!(
            authorize_capability("terminal.shell", WorkspaceTrust::Trusted),
            Ok(())
        );
    }
}
