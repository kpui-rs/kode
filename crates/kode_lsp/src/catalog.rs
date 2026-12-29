// @author kongweiguang
#![deny(unsafe_code)]

//! Declarative multi-language LSP and code formatter catalogs with live binary detection.
//!
//! All probing functions are pure filesystem/PATH lookups that never spawn language servers
//! or block the UI thread when invoked from background worker threads.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::path::PathBuf;

use crate::builtin_servers::{BUILTIN_SERVERS, BuiltinServerSpec};
use crate::discovery::PathIndex;

/// Canonical 9-language ordering surfaced first in Settings -> Language Servers.
pub const PRIMARY_LSP_SERVERS: &[&str] = &[
    "rust-analyzer",
    "typescript-language-server",
    "pyright",
    "gopls",
    "clangd",
    "jdtls",
    "vscode-json-language-server",
    "yaml-language-server",
    "lua-language-server",
];

/// Live availability and runtime status for one cataloged language server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LspInstallState {
    /// Disabled globally or via the per-language toggle.
    Disabled,
    /// Background PATH probe has not completed yet.
    Checking,
    /// No matching binary was found on `PATH`.
    NotInstalled,
    /// Binary exists on `PATH` and is ready to launch when enabled.
    Installed(PathBuf),
    /// Server process is actively running for the current workspace.
    Running(PathBuf),
    /// One-click installation command is currently running in the background.
    Installing,
    /// Last probe or installation attempt reported an error.
    Error(String),
}

impl LspInstallState {
    /// Returns whether the server binary is currently known to be installed or running.
    #[must_use]
    pub const fn is_available(&self) -> bool {
        matches!(self, Self::Installed(_) | Self::Running(_))
    }

    /// Returns whether the server is actively running.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running(_))
    }

    /// Returns the resolved binary path when known.
    #[must_use]
    pub fn resolved_path(&self) -> Option<&PathBuf> {
        match self {
            Self::Installed(path) | Self::Running(path) => Some(path),
            _ => None,
        }
    }
}

/// Snapshot entry combining static built-in metadata with live binary detection status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspCatalogEntry {
    /// Logical server name (for example `"rust-analyzer"`).
    pub server_name: &'static str,
    /// Human-friendly language label shown in Settings.
    pub display_label: &'static str,
    /// Primary language identifier used for per-language toggles.
    pub primary_language: &'static str,
    /// All language identifiers served by this server.
    pub languages: &'static [&'static str],
    /// Candidate executable names probed on `PATH`.
    pub executables: &'static [&'static str],
    /// Safe shell-free installer argv (empty when manual installation is required).
    pub install_argv: &'static [&'static str],
    /// User-readable installation command hint.
    pub install_hint: &'static str,
    /// LSP configuration section name, when defined.
    pub section: Option<&'static str>,
    /// Live enablement flag after applying per-language opt-outs.
    pub enabled: bool,
    /// Probed binary/runtime state.
    pub state: LspInstallState,
}

impl LspCatalogEntry {
    /// Returns whether one-click installation can be started directly for this server.
    #[must_use]
    pub const fn can_auto_install(&self) -> bool {
        !self.install_argv.is_empty()
    }
}

/// Builds catalog entries for the 9 primary languages (in canonical order) followed by extras.
///
/// Running and disabled checks are evaluated in memory; binary probing uses only `path_var`
/// and `pathext_var` so callers can invoke this on a worker thread or deterministically in tests.
#[must_use]
pub fn probe_catalog(
    path_var: Option<&OsStr>,
    pathext_var: Option<&OsStr>,
    master_enabled: bool,
    running_servers: &[String],
    disabled_languages: &BTreeSet<String>,
) -> Vec<LspCatalogEntry> {
    let mut ordered: Vec<&'static BuiltinServerSpec> = Vec::with_capacity(BUILTIN_SERVERS.len());
    for name in PRIMARY_LSP_SERVERS {
        if let Some(spec) = BUILTIN_SERVERS.iter().find(|s| s.server_name == *name) {
            ordered.push(spec);
        }
    }
    for spec in BUILTIN_SERVERS {
        if !PRIMARY_LSP_SERVERS.contains(&spec.server_name) {
            ordered.push(spec);
        }
    }
    probe_specs(
        ordered,
        path_var,
        pathext_var,
        master_enabled,
        running_servers,
        disabled_languages,
    )
}

fn probe_specs(
    ordered: Vec<&'static BuiltinServerSpec>,
    path_var: Option<&OsStr>,
    pathext_var: Option<&OsStr>,
    master_enabled: bool,
    running_servers: &[String],
    disabled_languages: &BTreeSet<String>,
) -> Vec<LspCatalogEntry> {
    let index = PathIndex::build(path_var, pathext_var);
    ordered
        .into_iter()
        .map(|spec| {
            let primary_language = spec.languages.first().copied().unwrap_or("");
            let lang_enabled = !spec
                .languages
                .iter()
                .all(|lang| disabled_languages.contains(*lang));
            let resolved = spec
                .executables
                .iter()
                .find_map(|exe| index.resolve(exe));
            let is_running = running_servers
                .iter()
                .any(|running| running == spec.server_name);
            let state = if !master_enabled || !lang_enabled {
                LspInstallState::Disabled
            } else if is_running {
                match resolved {
                    Some(path) => LspInstallState::Running(path),
                    None => LspInstallState::Running(PathBuf::from(spec.server_name)),
                }
            } else if let Some(path) = resolved {
                LspInstallState::Installed(path)
            } else {
                LspInstallState::NotInstalled
            };
            LspCatalogEntry {
                server_name: spec.server_name,
                display_label: spec.display_label,
                primary_language,
                languages: spec.languages,
                executables: spec.executables,
                install_argv: spec.install_argv,
                install_hint: spec.install_hint,
                section: spec.section,
                enabled: lang_enabled,
                state,
            }
        })
        .collect()
}

/// Convenience wrapper probing the current process `PATH` and `PATHEXT`.
#[must_use]
pub fn probe_catalog_live(
    master_enabled: bool,
    running_servers: &[String],
    disabled_languages: &BTreeSet<String>,
) -> Vec<LspCatalogEntry> {
    let path_var = env::var_os("PATH");
    let pathext_var = env::var_os("PATHEXT");
    probe_catalog(
        path_var.as_deref(),
        pathext_var.as_deref(),
        master_enabled,
        running_servers,
        disabled_languages,
    )
}

/// Returns the primary 9-language catalog entries matching Settings -> Language Servers.
///
/// Only probes the 9 primary servers instead of scanning every extra catalog entry on `PATH`.
#[must_use]
pub fn probe_primary_catalog(
    path_var: Option<&OsStr>,
    pathext_var: Option<&OsStr>,
    master_enabled: bool,
    running_servers: &[String],
    disabled_languages: &BTreeSet<String>,
) -> Vec<LspCatalogEntry> {
    let ordered: Vec<&'static BuiltinServerSpec> = PRIMARY_LSP_SERVERS
        .iter()
        .filter_map(|name| BUILTIN_SERVERS.iter().find(|s| s.server_name == *name))
        .collect();
    probe_specs(
        ordered,
        path_var,
        pathext_var,
        master_enabled,
        running_servers,
        disabled_languages,
    )
}

/// How a built-in external formatter receives source content and file path context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatterStdinMode {
    /// Source is piped on stdin and formatted output is read from stdout with fixed args.
    PlainStdin,
    /// Appends the active file path as the final argument (e.g. `prettier --stdin-filepath <path>`).
    AppendFilePath,
    /// Appends `--assume-filename=<path>` (e.g. `clang-format`).
    AssumeFilenameArg,
}

/// Declarative entry describing one supported external code formatter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatterSpec {
    /// Stable formatter identifier (matches CLI executable name).
    pub formatter_id: &'static str,
    /// Human-friendly display label shown in Settings -> Formatting.
    pub display_label: &'static str,
    /// Language IDs supported by this formatter.
    pub languages: &'static [&'static str],
    /// Executable probed on `PATH`.
    pub executable: &'static str,
    /// Fixed argument prefix before any file-path flag.
    pub args: &'static [&'static str],
    /// How file path context is passed alongside stdin.
    pub stdin_mode: FormatterStdinMode,
    /// Safe shell-free installer argv (empty when bundled with a toolchain).
    pub install_argv: &'static [&'static str],
    /// User-readable install command hint.
    pub install_hint: &'static str,
}

impl FormatterSpec {
    /// Builds the concrete argv vector for formatting `file_path` via stdin/stdout.
    #[must_use]
    pub fn build_args(&self, file_path: &str) -> Vec<String> {
        let mut args: Vec<String> = self.args.iter().map(|arg| (*arg).to_owned()).collect();
        match self.stdin_mode {
            FormatterStdinMode::PlainStdin => {}
            FormatterStdinMode::AppendFilePath => args.push(file_path.to_owned()),
            FormatterStdinMode::AssumeFilenameArg => {
                args.push(format!("--assume-filename={file_path}"));
            }
        }
        args
    }
}

/// Canonical built-in code formatter catalog aligned with `ref/winc`.
pub const BUILTIN_FORMATTERS: &[FormatterSpec] = &[
    FormatterSpec {
        formatter_id: "rustfmt",
        display_label: "Rust (rustfmt)",
        languages: &["rust"],
        executable: "rustfmt",
        args: &["--edition", "2024"],
        stdin_mode: FormatterStdinMode::PlainStdin,
        install_argv: &["rustup", "component", "add", "rustfmt"],
        install_hint: "rustup component add rustfmt",
    },
    FormatterSpec {
        formatter_id: "prettier",
        display_label: "Web / JSON / YAML (prettier)",
        languages: &["typescript", "javascript", "tsx", "jsx", "json", "jsonc", "yaml", "html", "css", "scss", "markdown"],
        executable: "prettier",
        args: &["--stdin-filepath"],
        stdin_mode: FormatterStdinMode::AppendFilePath,
        install_argv: &["npm", "install", "-g", "prettier"],
        install_hint: "npm install -g prettier",
    },
    FormatterSpec {
        formatter_id: "ruff",
        display_label: "Python (ruff)",
        languages: &["python"],
        executable: "ruff",
        args: &["format", "-"],
        stdin_mode: FormatterStdinMode::PlainStdin,
        install_argv: &["uv", "tool", "install", "ruff"],
        install_hint: "uv tool install ruff (or: pipx install ruff)",
    },
    FormatterSpec {
        formatter_id: "black",
        display_label: "Python (black)",
        languages: &["python"],
        executable: "black",
        args: &["--quiet", "-"],
        stdin_mode: FormatterStdinMode::PlainStdin,
        install_argv: &["uv", "tool", "install", "black"],
        install_hint: "uv tool install black (or: pipx install black)",
    },
    FormatterSpec {
        formatter_id: "gofmt",
        display_label: "Go (gofmt)",
        languages: &["go"],
        executable: "gofmt",
        args: &[],
        stdin_mode: FormatterStdinMode::PlainStdin,
        install_argv: &[],
        install_hint: "Bundled with the Go toolchain",
    },
    FormatterSpec {
        formatter_id: "clang-format",
        display_label: "C / C++ (clang-format)",
        languages: &["c", "cpp"],
        executable: "clang-format",
        args: &[],
        stdin_mode: FormatterStdinMode::AssumeFilenameArg,
        install_argv: &["winget", "install", "--id", "LLVM.LLVM", "-e"],
        install_hint: "winget install --id LLVM.LLVM -e",
    },
];

/// Binary availability status for one cataloged code formatter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatterStatus {
    /// Formatter binary was not found on `PATH`.
    NotInstalled,
    /// Formatter binary was resolved on `PATH`.
    Installed(PathBuf),
}

impl FormatterStatus {
    /// Returns whether the formatter executable is available.
    #[must_use]
    pub const fn is_installed(&self) -> bool {
        matches!(self, Self::Installed(_))
    }
}

/// Snapshot combining static formatter metadata with live `PATH` detection status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatterCatalogEntry {
    pub formatter_id: &'static str,
    pub display_label: &'static str,
    pub languages: &'static [&'static str],
    pub executable: &'static str,
    pub install_argv: &'static [&'static str],
    pub install_hint: &'static str,
    pub status: FormatterStatus,
}

impl FormatterCatalogEntry {
    /// Returns whether one-click installation can run directly for this formatter.
    #[must_use]
    pub const fn can_auto_install(&self) -> bool {
        !self.install_argv.is_empty()
    }
}

/// Probes every built-in formatter against explicit `PATH` and `PATHEXT` values.
#[must_use]
pub fn probe_formatters(
    path_var: Option<&OsStr>,
    pathext_var: Option<&OsStr>,
) -> Vec<FormatterCatalogEntry> {
    let index = PathIndex::build(path_var, pathext_var);
    BUILTIN_FORMATTERS
        .iter()
        .map(|spec| {
            let status = index
                .resolve(spec.executable)
                .map_or(FormatterStatus::NotInstalled, FormatterStatus::Installed);
            FormatterCatalogEntry {
                formatter_id: spec.formatter_id,
                display_label: spec.display_label,
                languages: spec.languages,
                executable: spec.executable,
                install_argv: spec.install_argv,
                install_hint: spec.install_hint,
                status,
            }
        })
        .collect()
}

/// Convenience wrapper probing built-in formatters on the current process `PATH`.
#[must_use]
pub fn probe_formatters_live() -> Vec<FormatterCatalogEntry> {
    let path_var = env::var_os("PATH");
    let pathext_var = env::var_os("PATHEXT");
    probe_formatters(path_var.as_deref(), pathext_var.as_deref())
}

/// Returns every built-in formatter supporting `language_id` (case-insensitive).
#[must_use]
pub fn formatters_for_language(language_id: &str) -> Vec<&'static FormatterSpec> {
    let lang = language_id.to_ascii_lowercase();
    BUILTIN_FORMATTERS
        .iter()
        .filter(|spec| spec.languages.contains(&lang.as_str()))
        .collect()
}

/// Returns the preferred built-in formatter for `language_id`, honoring an optional `preferred_id`.
#[must_use]
pub fn formatter_for_language(
    language_id: &str,
    preferred_id: Option<&str>,
) -> Option<&'static FormatterSpec> {
    let candidates = formatters_for_language(language_id);
    if let Some(preferred) = preferred_id.filter(|id| !id.trim().is_empty())
        && let Some(found) = candidates
            .iter()
            .copied()
            .find(|spec| spec.formatter_id.eq_ignore_ascii_case(preferred.trim()))
    {
        return Some(found);
    }
    candidates.into_iter().next()
}
