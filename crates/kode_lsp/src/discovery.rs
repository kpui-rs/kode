// @author kongweiguang
#![deny(unsafe_code)]

//! Local LSP server discovery with resolved executable paths and direct arguments.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::builtin_servers::BUILTIN_SERVERS;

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
    /// Project-root marker file names used to choose the workspace root.
    pub root_markers: Vec<String>,
}

impl LspServerConfig {
    /// Creates a new declarative server entry with empty arguments, languages, and markers.
    #[must_use]
    pub fn new(server_name: impl Into<String>, executable: impl Into<String>) -> Self {
        Self {
            server_name: server_name.into(),
            executable: executable.into(),
            args: Vec::new(),
            languages: Vec::new(),
            root_markers: Vec::new(),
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

    /// Attaches project-root marker file names used to locate the workspace root.
    #[must_use]
    pub fn with_root_markers(mut self, root_markers: Vec<String>) -> Self {
        self.root_markers = root_markers;
        self
    }
}

/// One resolved language server executable ready for direct spawning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredServer {
    /// Logical server name shown in status pills.
    pub server_name: String,
    /// Exact resolved executable path that would be spawned.
    pub resolved_path: PathBuf,
    /// Direct argument vector without shell expansion.
    pub args: Vec<String>,
    /// Language identifiers served by this binary.
    pub languages: Vec<String>,
    /// Project-root marker file names used to choose the workspace root.
    pub root_markers: Vec<String>,
    /// Whether this entry came from `PATH` discovery or explicit config.
    pub source: DiscoverySource,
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
                root_markers: cfg.root_markers.clone(),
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
            root_markers: vec!["Cargo.toml".to_owned(), "rust-project.json".to_owned()],
            source: DiscoverySource::PathLookup,
        });
        seen_names.insert("rust-analyzer".to_owned());
    }

    // Probe every remaining built-in server on PATH so discovery works without user config.
    for spec in BUILTIN_SERVERS {
        if seen_names.contains(spec.server_name) {
            continue;
        }
        for executable in spec.executables {
            if let Some(resolved) = resolve_executable(executable, path_var) {
                seen_names.insert(spec.server_name.to_owned());
                results.push(DiscoveredServer {
                    server_name: spec.server_name.to_owned(),
                    resolved_path: resolved,
                    args: spec.args.iter().map(|arg| (*arg).to_owned()).collect(),
                    languages: spec
                        .languages
                        .iter()
                        .map(|lang| (*lang).to_owned())
                        .collect(),
                    root_markers: spec.root_markers.iter().map(|m| (*m).to_owned()).collect(),
                    source: DiscoverySource::PathLookup,
                });
                break;
            }
        }
    }

    results
}

/// Resolves an executable against the current PATH without invoking a shell.
#[must_use]
pub fn resolve_lsp_executable(executable: &str) -> Option<PathBuf> {
    resolve_executable(executable.trim(), env::var_os("PATH").as_deref())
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
                let with_ext = dir.join(format!("{executable}.exe"));
                if let Some(found) = existing_file(&with_ext) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// Resolves regular executable files before a workspace changes the child process directory.
fn existing_file(path: &Path) -> Option<PathBuf> {
    if !path.is_file() {
        return None;
    }
    #[cfg(windows)]
    if path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    }) {
        return None;
    }
    path.canonicalize().ok()
}
