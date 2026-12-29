// @author kongweiguang
#![deny(unsafe_code)]

//! Read-only built-in LSP server discovery specifications.
//!
//! Entries describe candidate executables and external formatters without spawning processes.

use crate::discovery::LspServerConfig;

/// Built-in metadata entry pairing an LSP server with project-root markers and an optional formatter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinServerSpec {
    /// Logical server name shown in status pills.
    pub server_name: &'static str,
    /// Candidate executable names checked on `PATH`.
    pub executables: &'static [&'static str],
    /// Direct launch arguments passed without shell interpolation.
    pub args: &'static [&'static str],
    /// Language IDs handled by this server.
    pub languages: &'static [&'static str],
    /// Project-root marker file names used to choose the workspace root.
    pub root_markers: &'static [&'static str],
    /// Optional external formatter argv fallback when LSP formatting is unavailable.
    pub external_formatter: &'static [&'static str],
    /// Safe installation command suggested in status details (never executed automatically).
    pub install_hint: &'static str,
}

/// Complete built-in read-only server discovery table.
pub const BUILTIN_SERVERS: &[BuiltinServerSpec] = &[
    BuiltinServerSpec {
        server_name: "rust-analyzer",
        executables: &["rust-analyzer"],
        args: &[],
        languages: &["rust"],
        root_markers: &["Cargo.toml", "rust-project.json"],
        external_formatter: &["rustfmt", "--edition", "2024"],
        install_hint: "rustup component add rust-analyzer",
    },
    BuiltinServerSpec {
        server_name: "clangd",
        executables: &["clangd"],
        args: &["--background-index"],
        languages: &["c", "cpp"],
        root_markers: &[
            "compile_commands.json",
            "CMakeLists.txt",
            "Makefile",
            "build.gradle",
        ],
        external_formatter: &["clang-format"],
        install_hint: "winget install LLVM.LLVM",
    },
    BuiltinServerSpec {
        server_name: "typescript-language-server",
        executables: &["typescript-language-server"],
        args: &["--stdio"],
        languages: &["typescript", "javascript", "tsx", "jsx"],
        root_markers: &["tsconfig.json", "jsconfig.json", "package.json"],
        external_formatter: &["prettier", "--stdin-filepath"],
        install_hint: "npm install -g typescript-language-server typescript",
    },
    BuiltinServerSpec {
        server_name: "pyright",
        executables: &["basedpyright-langserver", "pyright-langserver"],
        args: &["--stdio"],
        languages: &["python"],
        root_markers: &[
            "pyproject.toml",
            "pyrightconfig.json",
            "setup.py",
            "requirements.txt",
        ],
        external_formatter: &["ruff", "format", "-"],
        install_hint: "pipx install basedpyright",
    },
    BuiltinServerSpec {
        server_name: "gopls",
        executables: &["gopls"],
        args: &["serve"],
        languages: &["go"],
        root_markers: &["go.mod", "go.work"],
        external_formatter: &["gofmt"],
        install_hint: "go install golang.org/x/tools/gopls@latest",
    },
    BuiltinServerSpec {
        server_name: "jdtls",
        executables: &["jdtls"],
        args: &[],
        languages: &["java"],
        root_markers: &["pom.xml", "build.gradle", "settings.gradle", ".project"],
        external_formatter: &["google-java-format"],
        install_hint: "winget install EclipseAdoptium.Temurin.21.JDK",
    },
    BuiltinServerSpec {
        server_name: "kotlin-language-server",
        executables: &["kotlin-language-server"],
        args: &[],
        languages: &["kotlin"],
        root_markers: &["build.gradle.kts", "settings.gradle.kts"],
        external_formatter: &[],
        install_hint: "Install kotlin-language-server from GitHub releases",
    },
    BuiltinServerSpec {
        server_name: "vscode-json-language-server",
        executables: &["vscode-json-language-server"],
        args: &["--stdio"],
        languages: &["json", "jsonc"],
        root_markers: &["package.json", "tsconfig.json"],
        external_formatter: &[],
        install_hint: "npm install -g vscode-langservers-extracted",
    },
    BuiltinServerSpec {
        server_name: "yaml-language-server",
        executables: &["yaml-language-server"],
        args: &["--stdio"],
        languages: &["yaml"],
        root_markers: &["docker-compose.yml", ".github", "Chart.yaml"],
        external_formatter: &[],
        install_hint: "npm install -g yaml-language-server",
    },
    BuiltinServerSpec {
        server_name: "taplo",
        executables: &["taplo"],
        args: &["lsp", "stdio"],
        languages: &["toml"],
        root_markers: &["Cargo.toml", "pyproject.toml"],
        external_formatter: &[],
        install_hint: "cargo install taplo-cli --locked",
    },
    BuiltinServerSpec {
        server_name: "vscode-html-language-server",
        executables: &["vscode-html-language-server"],
        args: &["--stdio"],
        languages: &["html"],
        root_markers: &["package.json", "index.html"],
        external_formatter: &["prettier", "--stdin-filepath"],
        install_hint: "npm install -g vscode-langservers-extracted",
    },
    BuiltinServerSpec {
        server_name: "vscode-css-language-server",
        executables: &["vscode-css-language-server"],
        args: &["--stdio"],
        languages: &["css", "scss", "less"],
        root_markers: &["package.json", "tsconfig.json"],
        external_formatter: &["prettier", "--stdin-filepath"],
        install_hint: "npm install -g vscode-langservers-extracted",
    },
    BuiltinServerSpec {
        server_name: "vue-language-server",
        executables: &["vue-language-server"],
        args: &["--stdio"],
        languages: &["vue"],
        root_markers: &["package.json", "tsconfig.json", "vite.config.ts", "vite.config.js"],
        external_formatter: &["prettier", "--stdin-filepath"],
        install_hint: "npm install -g @vue/language-server",
    },
    BuiltinServerSpec {
        server_name: "lua-language-server",
        executables: &["lua-language-server"],
        args: &[],
        languages: &["lua"],
        root_markers: &[".luarc.json", ".luarc.jsonc", ".luacheckrc"],
        external_formatter: &["stylua", "-"],
        install_hint: "winget install LuaLS.lua-language-server",
    },
    BuiltinServerSpec {
        server_name: "bash-language-server",
        executables: &["bash-language-server"],
        args: &["start"],
        languages: &["sh", "bash", "shellscript"],
        root_markers: &[".git", ".shellcheckrc"],
        external_formatter: &["shfmt"],
        install_hint: "npm install -g bash-language-server",
    },
    BuiltinServerSpec {
        server_name: "marksman",
        executables: &["marksman"],
        args: &["server"],
        languages: &["markdown"],
        root_markers: &[".marksman.toml", ".git"],
        external_formatter: &[],
        install_hint: "winget install Artempyanykh.Marksman",
    },
];

/// Missing-server guidance shown for one unsupported language without auto-installing anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingServerHint {
    /// Preferred built-in server name for the language.
    pub server_name: &'static str,
    /// Preferred executable name checked on `PATH`.
    pub executable: &'static str,
    /// Safe installation command the user may run manually.
    pub install_command: &'static str,
    /// Settings key where a custom server entry can be added.
    pub settings_entry: &'static str,
}

/// Returns the built-in installation guidance for `language_id`, if one is known.
#[must_use]
pub fn missing_server_hint(language_id: &str) -> Option<MissingServerHint> {
    let lang = language_id.to_ascii_lowercase();
    BUILTIN_SERVERS
        .iter()
        .find(|spec| spec.languages.contains(&lang.as_str()))
        .map(|spec| MissingServerHint {
            server_name: spec.server_name,
            executable: spec.executables.first().copied().unwrap_or(""),
            install_command: spec.install_hint,
            settings_entry: "lsp.servers",
        })
}

/// Converts the built-in discovery table into [`LspServerConfig`] entries for `PATH` probing.
#[must_use]
pub fn builtin_server_configs() -> Vec<LspServerConfig> {
    let mut configs = Vec::new();
    for spec in BUILTIN_SERVERS {
        for exe in spec.executables {
            configs.push(
                LspServerConfig::new(spec.server_name, *exe)
                    .with_args(spec.args.iter().map(|s| (*s).to_owned()).collect())
                    .with_languages(spec.languages.iter().map(|s| (*s).to_owned()).collect())
                    .with_root_markers(spec.root_markers.iter().map(|s| (*s).to_owned()).collect()),
            );
        }
    }
    configs
}

/// Returns the project-root marker file names for one language's preferred server.
#[must_use]
pub fn root_markers_for_language(language_id: &str) -> Vec<&'static str> {
    let lang = language_id.to_ascii_lowercase();
    BUILTIN_SERVERS
        .iter()
        .find(|spec| spec.languages.contains(&lang.as_str()))
        .map_or_else(Vec::new, |spec| spec.root_markers.to_vec())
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
