// @author kongweiguang
#![deny(unsafe_code)]

//! Trust-gated LSP server discovery and per-binary consent verification.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use kode_core::services::WorkspaceTrust;
use kode_core::workbench::authorize_capability;

/// Origin of a discovered language server executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiscoverySource {
    /// Found by searching the process `PATH` environment variable.
    PathLookup,
    /// Declared explicitly in user or workspace `lsp.servers` configuration.
    ConfigOverride,
}

/// Declarative entry describing one language server binary from settings (`lsp.servers`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspServerConfig {
    /// Logical server name (for example `"rust-analyzer"`).
    pub server_name: String,
    /// Configured executable name or absolute path.
    pub executable: String,
    /// Argument vector passed directly without shell interpolation.
    pub args: Vec<String>,
    /// Language identifiers handled by this server (for example `["rust"]`).
    pub languages: Vec<String>,
}

impl LspServerConfig {
    /// Creates a new declarative server entry with empty arguments and languages.
    #[must_use]
    pub fn new(server_name: impl Into<String>, executable: impl Into<String>) -> Self {
        Self {
            server_name: server_name.into(),
            executable: executable.into(),
            args: Vec::new(),
            languages: Vec::new(),
        }
    }

    /// Attaches command-line arguments in exact order.
    #[must_use]
    pub fn with_args(mut self, args: Vec<String>) -> Self {
        self.args = args;
        self
    }

    /// Attaches supported language identifiers.
    #[must_use]
    pub fn with_languages(mut self, languages: Vec<String>) -> Self {
        self.languages = languages;
        self
    }
}

/// One resolved language server executable ready for trust gating before spawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredServer {
    /// Logical server name shown in UI prompts and status pills.
    pub server_name: String,
    /// Exact resolved executable path that would be spawned.
    pub resolved_path: PathBuf,
    /// Direct argument vector without shell expansion.
    pub args: Vec<String>,
    /// Language identifiers served by this binary.
    pub languages: Vec<String>,
    /// Whether this entry came from `PATH` discovery or explicit config.
    pub source: DiscoverySource,
}

/// Consent card model displayed before spawning any external LSP binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspTrustPrompt {
    /// Logical server name (for example `"rust-analyzer"`).
    pub server_name: String,
    /// Exact executable path resolved on disk that the user is asked to approve.
    pub resolved_path: PathBuf,
    /// Workspace root requesting execution of the binary.
    pub workspace_root: PathBuf,
}

impl LspTrustPrompt {
    /// Builds a consent prompt from one discovered server and workspace root.
    #[must_use]
    pub fn new(server: &DiscoveredServer, workspace_root: &Path) -> Self {
        Self {
            server_name: server.server_name.clone(),
            resolved_path: server.resolved_path.clone(),
            workspace_root: workspace_root.to_path_buf(),
        }
    }
}

/// Decision returned by [`LspTrustGate::authorize_spawn`] before any external binary is spawned.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LspLaunchDecision {
    /// Workspace is trusted and the exact resolved binary path has explicit user consent.
    Allowed(DiscoveredServer),
    /// Workspace is trusted, but this exact `(workspace, server, resolved_path)` lacks consent.
    NeedsConsent(LspTrustPrompt),
    /// Workspace is untrusted; spawning is strictly forbidden regardless of prior consent.
    WorkspaceUntrusted(LspTrustPrompt),
}

/// Exact consent key so changing either the workspace or binary path invalidates approval.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ConsentKey {
    workspace_root: PathBuf,
    server_name: String,
    resolved_path: PathBuf,
}

/// Enforces Workspace Trust and per-binary user consent prior to spawning external LSP servers.
#[derive(Clone, Debug)]
pub struct LspTrustGate {
    trust: WorkspaceTrust,
    consented: BTreeSet<ConsentKey>,
}

impl Default for LspTrustGate {
    /// Starts in the safest untrusted state with zero pre-approved binaries.
    fn default() -> Self {
        Self::new(WorkspaceTrust::Untrusted)
    }
}

impl LspTrustGate {
    /// Creates a new gate bound to the current workspace trust level.
    #[must_use]
    pub const fn new(trust: WorkspaceTrust) -> Self {
        Self {
            trust,
            consented: BTreeSet::new(),
        }
    }

    /// Returns the active workspace trust level.
    #[must_use]
    pub const fn trust(&self) -> WorkspaceTrust {
        self.trust
    }

    /// Updates workspace trust; revoking trust blocks launches immediately.
    pub fn set_trust(&mut self, trust: WorkspaceTrust) {
        self.trust = trust;
        if trust == WorkspaceTrust::Untrusted {
            self.consented.clear();
        }
    }

    /// Records explicit user consent for one exact resolved binary inside one workspace.
    pub fn grant_consent(&mut self, prompt: &LspTrustPrompt) {
        self.consented.insert(ConsentKey {
            workspace_root: prompt.workspace_root.clone(),
            server_name: prompt.server_name.clone(),
            resolved_path: prompt.resolved_path.clone(),
        });
    }

    /// Removes all saved approvals for a workspace (for example on trust revocation).
    pub fn revoke_workspace(&mut self, workspace_root: &Path) {
        self.consented
            .retain(|entry| entry.workspace_root != workspace_root);
    }

    /// Checks whether spawning `server` in `workspace_root` is currently permitted.
    ///
    /// Returns [`LspLaunchDecision::WorkspaceUntrusted`] whenever workspace trust denies
    /// `lsp.server`, and [`LspLaunchDecision::NeedsConsent`] until the exact resolved binary
    /// path has been explicitly approved by the user.
    #[must_use]
    pub fn authorize_spawn(
        &self,
        server: &DiscoveredServer,
        workspace_root: &Path,
    ) -> LspLaunchDecision {
        let prompt = LspTrustPrompt::new(server, workspace_root);
        if authorize_capability("lsp.server", self.trust).is_err() {
            return LspLaunchDecision::WorkspaceUntrusted(prompt);
        }
        let key = ConsentKey {
            workspace_root: prompt.workspace_root.clone(),
            server_name: prompt.server_name.clone(),
            resolved_path: prompt.resolved_path.clone(),
        };
        if self.consented.contains(&key) {
            LspLaunchDecision::Allowed(server.clone())
        } else {
            LspLaunchDecision::NeedsConsent(prompt)
        }
    }
}

/// Discovers `rust-analyzer` on the current process `PATH` plus any custom `lsp.servers` entries.
#[must_use]
pub fn discover_lsp_servers(custom_servers: &[LspServerConfig]) -> Vec<DiscoveredServer> {
    let path_var = env::var_os("PATH");
    discover_lsp_servers_in_path(path_var.as_deref(), custom_servers)
}

/// Discovers `rust-analyzer` and custom `lsp.servers` using an explicit `PATH` value.
///
/// Custom entries override built-in discovery when they share the same `server_name`.
/// Executables that cannot be resolved to an existing file are skipped cleanly.
#[must_use]
pub fn discover_lsp_servers_in_path(
    path_var: Option<&OsStr>,
    custom_servers: &[LspServerConfig],
) -> Vec<DiscoveredServer> {
    let mut results = Vec::new();
    let mut seen_names = BTreeSet::new();

    // Custom config entries take priority so users can pin a specific binary path.
    for cfg in custom_servers {
        let name = cfg.server_name.trim();
        let exe = cfg.executable.trim();
        if name.is_empty() || exe.is_empty() {
            continue;
        }
        if let Some(resolved) = resolve_executable(exe, path_var) {
            seen_names.insert(name.to_owned());
            results.push(DiscoveredServer {
                server_name: name.to_owned(),
                resolved_path: resolved,
                args: cfg.args.clone(),
                languages: cfg.languages.clone(),
                source: DiscoverySource::ConfigOverride,
            });
        }
    }

    if !seen_names.contains("rust-analyzer")
        && let Some(resolved) = resolve_executable("rust-analyzer", path_var)
    {
        results.push(DiscoveredServer {
            server_name: "rust-analyzer".to_owned(),
            resolved_path: resolved,
            args: Vec::new(),
            languages: vec!["rust".to_owned()],
            source: DiscoverySource::PathLookup,
        });
    }

    results
}

/// Resolves an explicit path or bare executable name against `path_var` without executing it.
fn resolve_executable(executable: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let candidate = Path::new(executable);
    if candidate.is_absolute() || executable.contains(['/', '\\']) {
        return existing_file(candidate);
    }
    let dirs = path_var?;
    for dir in env::split_paths(dirs) {
        let direct = dir.join(executable);
        if let Some(found) = existing_file(&direct) {
            return Some(found);
        }
        #[cfg(windows)]
        {
            if candidate.extension().is_none() {
                for ext in ["exe", "cmd", "bat"] {
                    let with_ext = dir.join(format!("{executable}.{ext}"));
                    if let Some(found) = existing_file(&with_ext) {
                        return Some(found);
                    }
                }
            }
        }
    }
    None
}

/// Accepts only existing regular files so directories on `PATH` are never mistaken for binaries.
fn existing_file(path: &Path) -> Option<PathBuf> {
    path.is_file().then(|| path.to_path_buf())
}
