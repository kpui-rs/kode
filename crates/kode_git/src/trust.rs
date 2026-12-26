// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    deprecated,
    reason = "This module preserves the Wave 1B-App compatibility surface"
)]

//! Deprecated source-compatible names retained for the Wave 1B-App migration window.

use std::ffi::OsString;
use std::path::Path;

use crate::config_audit::{GitRepoSafety, audit_common_config_only, audit_config_text};

/// One legacy configuration finding retained for source compatibility.
#[deprecated(note = "use GitConfigFinding")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustFinding {
    /// Legacy dotted key name.
    pub key: String,
    /// Legacy redacted configured value.
    pub value: String,
}

/// Legacy repository state retained until Wave 1B-App removes its old references.
#[deprecated(note = "use GitRepoSafety")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoTrustState {
    /// No restricted directives were found.
    Trusted,
    /// Restricted directives were found or the configuration could not be audited.
    Untrusted {
        /// Legacy findings converted from the new audit model.
        findings: Vec<TrustFinding>,
    },
    /// Legacy read-only policy state.
    SafeReadOnly {
        /// Legacy findings converted from the new audit model.
        findings: Vec<TrustFinding>,
    },
}

impl RepoTrustState {
    /// Reports whether the legacy state requires an isolated read path.
    #[must_use]
    pub const fn requires_safe_isolation(&self) -> bool {
        matches!(self, Self::Untrusted { .. } | Self::SafeReadOnly { .. })
    }

    /// Returns legacy findings associated with the state.
    #[must_use]
    pub fn findings(&self) -> &[TrustFinding] {
        match self {
            Self::Trusted => &[],
            Self::Untrusted { findings } | Self::SafeReadOnly { findings } => findings,
        }
    }
}

/// Audits the common Git config through the new fail-closed parser for legacy callers.
#[must_use]
pub fn audit_common_dir_config(common_dir: &Path) -> RepoTrustState {
    from_safety(audit_common_config_only(common_dir))
}

/// Audits a standalone Git config fragment for legacy callers.
#[deprecated(note = "use audit_repo_config for a resolved repository")]
#[must_use]
pub fn audit_config_str(contents: &str) -> RepoTrustState {
    from_safety(audit_config_text(contents))
}

/// Builds the historical isolated read overrides for source compatibility.
#[must_use]
pub fn safe_readonly_git_args(empty_hooks_dir: &Path) -> Vec<OsString> {
    vec![
        OsString::from("-c"),
        OsString::from("core.fsmonitor=false"),
        OsString::from("-c"),
        OsString::from("core.pager=cat"),
        OsString::from("-c"),
        OsString::from("diff.external="),
        OsString::from("-c"),
        OsString::from(format!("core.hooksPath={}", empty_hooks_dir.display())),
    ]
}

pub(crate) fn legacy_to_safety(state: RepoTrustState, source: &Path) -> GitRepoSafety {
    match state {
        RepoTrustState::Trusted => GitRepoSafety::Clean,
        RepoTrustState::Untrusted { findings } | RepoTrustState::SafeReadOnly { findings } => {
            GitRepoSafety::Restricted(crate::config_audit::GitConfigAudit {
                findings: findings
                    .into_iter()
                    .map(|finding| crate::config_audit::GitConfigFinding {
                        key: finding.key,
                        value: finding.value,
                        source: source.to_path_buf(),
                    })
                    .collect(),
            })
        }
    }
}

pub(crate) fn safety_to_legacy(safety: GitRepoSafety) -> RepoTrustState {
    from_safety(safety)
}

fn from_safety(safety: GitRepoSafety) -> RepoTrustState {
    match safety {
        GitRepoSafety::Clean => RepoTrustState::Trusted,
        GitRepoSafety::Restricted(audit) => RepoTrustState::Untrusted {
            findings: audit
                .findings()
                .iter()
                .map(|finding| TrustFinding {
                    key: finding.key().to_owned(),
                    value: finding.value().to_owned(),
                })
                .collect(),
        },
        GitRepoSafety::Unreadable => RepoTrustState::Untrusted {
            findings: vec![TrustFinding {
                key: "config.audit.unreadable".to_owned(),
                value: "configuration could not be audited".to_owned(),
            }],
        },
    }
}
