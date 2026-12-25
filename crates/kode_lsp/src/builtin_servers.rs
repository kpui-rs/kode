// @author kongweiguang
#![deny(unsafe_code)]

//! Read-only built-in LSP server discovery specifications (§4.5).
//!
//! Entries describe candidate executables and external formatters only; no binary is ever
//! spawned without explicit authorization from [`crate::LspTrustGate`].

use crate::discovery::LspServerConfig;

/// Built-in metadata entry pairing an LSP server with an optional external formatter fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinServerSpec {
    /// Logical server name shown in UI prompts and status pills.
    pub server_name: &'static str,
    /// Candidate executable names checked on `PATH`.
    pub executables: &'static [&'static str],
    /// Direct launch arguments passed without shell interpolation.
    pub args: &'static [&'static str],
    /// Language IDs handled by this server.
    pub languages: &'static [&'static str],
    /// Optional external formatter argv fallback when LSP formatting is unavailable.
    pub external_formatter: &'static [&'static str],
}

/// Complete built-in read-only server discovery table matching `kode/09` §4.5.
pub const BUILTIN_SERVERS: &[BuiltinServerSpec] = &[
    BuiltinServerSpec {
        server_name: "rust-analyzer",
        executables: &["rust-analyzer"],
        args: &[],
        languages: &["rust"],
        external_formatter: &["rustfmt", "--edition", "2024"],
    },
    BuiltinServerSpec {
        server_name: "clangd",
        executables: &["clangd"],
        args: &["--background-index"],
        languages: &["c", "cpp"],
        external_formatter: &["clang-format"],
    },
    BuiltinServerSpec {
        server_name: "typescript-language-server",
        executables: &["typescript-language-server"],
        args: &["--stdio"],
        languages: &["typescript", "javascript", "tsx", "jsx"],
        external_formatter: &["prettier", "--stdin-filepath"],
    },
    BuiltinServerSpec {
        server_name: "pyright",
        executables: &["basedpyright-langserver", "pyright-langserver"],
        args: &["--stdio"],
        languages: &["python"],
        external_formatter: &["ruff", "format", "-"],
    },
    BuiltinServerSpec {
        server_name: "gopls",
        executables: &["gopls"],
        args: &["serve"],
        languages: &["go"],
        external_formatter: &["gofmt"],
    },
    BuiltinServerSpec {
        server_name: "jdtls",
        executables: &["jdtls"],
        args: &[],
        languages: &["java"],
        external_formatter: &["google-java-format"],
    },
    BuiltinServerSpec {
        server_name: "kotlin-language-server",
        executables: &["kotlin-language-server"],
        args: &[],
        languages: &["kotlin"],
        external_formatter: &[],
    },
    BuiltinServerSpec {
        server_name: "vscode-json-language-server",
        executables: &["vscode-json-language-server"],
        args: &["--stdio"],
        languages: &["json", "jsonc"],
        external_formatter: &[],
    },
    BuiltinServerSpec {
        server_name: "yaml-language-server",
        executables: &["yaml-language-server"],
        args: &["--stdio"],
        languages: &["yaml"],
        external_formatter: &[],
    },
    BuiltinServerSpec {
        server_name: "taplo",
        executables: &["taplo"],
        args: &["lsp", "stdio"],
        languages: &["toml"],
        external_formatter: &[],
    },
];

/// Converts the built-in discovery table into [`LspServerConfig`] entries for `PATH` probing.
#[must_use]
pub fn builtin_server_configs() -> Vec<LspServerConfig> {
    let mut configs = Vec::new();
    for spec in BUILTIN_SERVERS {
        for exe in spec.executables {
            configs.push(
                LspServerConfig::new(spec.server_name, *exe)
                    .with_args(spec.args.iter().map(|s| (*s).to_owned()).collect())
                    .with_languages(spec.languages.iter().map(|s| (*s).to_owned()).collect()),
            );
        }
    }
    configs
}

/// Returns built-in server specs matching `language_id` (case-insensitive).
#[must_use]
pub fn servers_for_language(language_id: &str) -> Vec<&'static BuiltinServerSpec> {
    let lang = language_id.to_ascii_lowercase();
    BUILTIN_SERVERS
        .iter()
        .filter(|spec| spec.languages.contains(&lang.as_str()))
        .collect()
}
