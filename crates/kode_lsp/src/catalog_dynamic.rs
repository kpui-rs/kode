// @author kongweiguang
#![deny(unsafe_code)]

//! Dynamic owned LSP server and code formatter specs contributed by enabled plugins.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::PathBuf;

use crate::catalog::{FormatterStdinMode, LspInstallState};
use crate::discovery::PathIndex;

/// Owned language server descriptor registered dynamically by an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicLspServerSpec {
    pub plugin_id: String,
    pub server_name: String,
    pub display_label: String,
    pub languages: Vec<String>,
    pub executables: Vec<String>,
    pub args: Vec<String>,
    pub install_hint: String,
    pub config_section: Option<String>,
}

/// Owned formatter descriptor registered dynamically by an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicFormatterSpec {
    pub plugin_id: String,
    pub formatter_id: String,
    pub display_label: String,
    pub languages: Vec<String>,
    pub executable: String,
    pub args: Vec<String>,
    pub stdin_mode: FormatterStdinMode,
}

impl DynamicFormatterSpec {
    /// Parses a manifest `stdin_mode` string into the typed formatter mode enum.
    #[must_use]
    pub fn parse_stdin_mode(raw: &str) -> FormatterStdinMode {
        match raw.trim().to_ascii_lowercase().as_str() {
            "append_file_path" | "filepath" => FormatterStdinMode::AppendFilePath,
            "assume_filename" | "assume_filename_arg" => FormatterStdinMode::AssumeFilenameArg,
            _ => FormatterStdinMode::PlainStdin,
        }
    }

    /// Builds the concrete argv vector for formatting `file_path` via stdin/stdout.
    #[must_use]
    pub fn build_args(&self, file_path: &str) -> Vec<String> {
        let mut args = self.args.clone();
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

/// Overlay holding dynamically registered plugin LSP servers and formatters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DynamicToolCatalog {
    pub lsp_servers: Vec<DynamicLspServerSpec>,
    pub formatters: Vec<DynamicFormatterSpec>,
}

impl DynamicToolCatalog {
    /// Creates an empty overlay.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all dynamic descriptors (called before re-syncing a new plugin generation).
    pub fn clear(&mut self) {
        self.lsp_servers.clear();
        self.formatters.clear();
    }

    /// Probes dynamic LSP descriptors against an explicit `PATH` and `PATHEXT`.
    #[must_use]
    pub fn probe_lsp_servers(
        &self,
        path_var: Option<&OsStr>,
        pathext_var: Option<&OsStr>,
        master_enabled: bool,
        running_servers: &[String],
        disabled_languages: &BTreeSet<String>,
    ) -> Vec<(DynamicLspServerSpec, LspInstallState)> {
        let index = PathIndex::build(path_var, pathext_var);
        self.lsp_servers
            .iter()
            .map(|spec| {
                let lang_enabled = !spec
                    .languages
                    .iter()
                    .all(|lang| disabled_languages.contains(&lang.to_ascii_lowercase()));
                let resolved = spec.executables.iter().find_map(|exe| index.resolve(exe));
                let is_running = running_servers.iter().any(|r| r == &spec.server_name);
                let state = if !master_enabled || !lang_enabled {
                    LspInstallState::Disabled
                } else if is_running {
                    LspInstallState::Running(
                        resolved.unwrap_or_else(|| PathBuf::from(&spec.server_name)),
                    )
                } else if let Some(path) = resolved {
                    LspInstallState::Installed(path)
                } else {
                    LspInstallState::NotInstalled
                };
                (spec.clone(), state)
            })
            .collect()
    }

    /// Resolves the preferred dynamic formatter supporting `language_id` (case-insensitive).
    #[must_use]
    pub fn formatter_for_language(
        &self,
        language_id: &str,
        preferred_id: Option<&str>,
    ) -> Option<&DynamicFormatterSpec> {
        let lang = language_id.to_ascii_lowercase();
        if let Some(preferred) = preferred_id.filter(|id| !id.trim().is_empty()) {
            let trimmed = preferred.trim();
            if let Some(found) = self.formatters.iter().find(|spec| {
                spec.formatter_id.eq_ignore_ascii_case(trimmed)
                    && spec.languages.iter().any(|l| l.eq_ignore_ascii_case(&lang))
            }) {
                return Some(found);
            }
        }
        self.formatters
            .iter()
            .find(|spec| spec.languages.iter().any(|l| l.eq_ignore_ascii_case(&lang)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_catalog_resolves_formatter_and_probes_disabled_lsp() {
        let mut catalog = DynamicToolCatalog::new();
        catalog.formatters.push(DynamicFormatterSpec {
            plugin_id: "demo.fmt".to_owned(),
            formatter_id: "demo-fmt".to_owned(),
            display_label: "Demo Format".to_owned(),
            languages: vec!["demo".to_owned()],
            executable: "demo-fmt".to_owned(),
            args: vec!["--stdin".to_owned()],
            stdin_mode: DynamicFormatterSpec::parse_stdin_mode("assume_filename"),
        });
        catalog.lsp_servers.push(DynamicLspServerSpec {
            plugin_id: "demo.lsp".to_owned(),
            server_name: "demo-ls".to_owned(),
            display_label: "Demo LS".to_owned(),
            languages: vec!["demo".to_owned()],
            executables: vec!["demo-ls".to_owned()],
            args: Vec::new(),
            install_hint: "install demo-ls".to_owned(),
            config_section: None,
        });
        let found = catalog.formatter_for_language("DEMO", None);
        assert_eq!(
            found.map(|f| f.build_args("a.demo")),
            Some(vec!["--stdin".to_owned(), "--assume-filename=a.demo".to_owned()])
        );
        let probed = catalog.probe_lsp_servers(None, None, false, &[], &BTreeSet::new());
        assert_eq!(probed.len(), 1);
        assert_eq!(probed[0].1, LspInstallState::Disabled);
        catalog.clear();
        assert!(catalog.formatter_for_language("demo", None).is_none());
    }
}
