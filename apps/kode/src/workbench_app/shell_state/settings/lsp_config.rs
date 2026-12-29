// @author kongweiguang
#![deny(unsafe_code)]

//! Per-language LSP enable/disable state and code formatter configuration hydrated from JSONC.

use std::collections::{BTreeMap, BTreeSet};

use kode_core::workbench::{JsonValue, JsoncParser};
use kode_lsp::{BUILTIN_FORMATTERS, formatter_for_language};

/// Per-language LSP toggle preferences stored separately from the global `lsp.enabled` gate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LspLanguageConfig {
    /// Lowercased language IDs explicitly opted out by the user (`"lsp.disabledLanguages"`).
    pub(crate) disabled_languages: BTreeSet<String>,
}

impl LspLanguageConfig {
    /// Hydrates per-language opt-outs from JSONC without failing on malformed or unknown keys.
    ///
    /// Supports both `"lsp.disabledLanguages": ["python"]` and per-language objects
    /// `"lsp.languages": { "python": { "enabled": false } }`.
    #[must_use]
    pub(crate) fn hydrate_from_jsonc(source: &str) -> Self {
        let mut config = Self::default();
        let Ok(root) = JsoncParser.parse(source) else {
            return config;
        };
        if let Some(items) = root.get("lsp.disabledLanguages").and_then(JsonValue::as_array) {
            for item in items {
                if let Some(lang) = item.as_str() {
                    let normalized = lang.trim().to_ascii_lowercase();
                    if !normalized.is_empty() {
                        config.disabled_languages.insert(normalized);
                    }
                }
            }
        }
        if let Some(obj) = root.get("lsp.languages").and_then(JsonValue::as_object) {
            for (lang, entry) in obj {
                if entry.get("enabled").and_then(JsonValue::as_bool) == Some(false) {
                    let normalized = lang.trim().to_ascii_lowercase();
                    if !normalized.is_empty() {
                        config.disabled_languages.insert(normalized);
                    }
                }
            }
        }
        config
    }

    /// Returns whether `language_id` should run a language server given the global switch.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_language_enabled(&self, master_enabled: bool, language_id: &str) -> bool {
        master_enabled
            && !self
                .disabled_languages
                .contains(&language_id.trim().to_ascii_lowercase())
    }

    /// Updates the per-language opt-out flag for `language_id`.
    #[cfg(test)]
    pub(crate) fn set_language_enabled(&mut self, language_id: &str, enabled: bool) {
        let key = language_id.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        if enabled {
            self.disabled_languages.remove(&key);
        } else {
            self.disabled_languages.insert(key);
        }
    }

    /// Formats `disabled_languages` as a deterministic JSON array literal for JSONC persistence.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn to_disabled_json_array(&self) -> String {
        let items: Vec<String> = self
            .disabled_languages
            .iter()
            .map(|lang| {
                let escaped = lang.replace('\\', "\\\\").replace('"', "\\\"");
                format!("\"{escaped}\"")
            })
            .collect();
        format!("[{}]", items.join(", "))
    }
}

/// Code formatter preferences hydrated from `editor.formatOnSave` and `editor.formatters.*`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FormatterConfig {
    /// Whether saving a document triggers bounded formatting before writing to disk.
    pub(crate) format_on_save: bool,
    /// Optional per-language preferred formatter ID or custom CLI command string.
    pub(crate) overrides: BTreeMap<String, String>,
}

impl FormatterConfig {
    /// Hydrates formatter settings from JSONC while keeping invalid entries ignored safely.
    #[must_use]
    pub(crate) fn hydrate_from_jsonc(source: &str) -> Self {
        let mut config = Self::default();
        let Ok(root) = JsoncParser.parse(source) else {
            return config;
        };
        if let Some(enabled) = root.get("editor.formatOnSave").and_then(JsonValue::as_bool) {
            config.format_on_save = enabled;
        }
        if let Some(obj) = root.as_object() {
            for (key, value) in obj {
                if let Some(lang) = key.strip_prefix("editor.formatters.")
                    && let Some(cmd) = value.as_str()
                {
                    let trimmed = cmd.trim();
                    if !lang.trim().is_empty() && !trimmed.is_empty() {
                        config
                            .overrides
                            .insert(lang.trim().to_ascii_lowercase(), trimmed.to_owned());
                    }
                }
            }
        }
        config
    }

    /// Returns the preferred formatter ID for `language_id`, checking user overrides first.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn preferred_formatter_id(&self, language_id: &str) -> Option<String> {
        let key = language_id.trim().to_ascii_lowercase();
        if let Some(raw) = self.overrides.get(&key)
            && let Some(first) = raw.split_whitespace().next()
        {
            return Some(first.to_owned());
        }
        formatter_for_language(&key, None).map(|spec| spec.formatter_id.to_owned())
    }

    /// Resolves `(program, args)` for formatting `file_path` using overrides or built-in defaults.
    #[must_use]
    pub(crate) fn resolve_command_for_path(
        &self,
        language_id: &str,
        file_path: &str,
    ) -> Option<(String, Vec<String>)> {
        let key = language_id.trim().to_ascii_lowercase();
        if let Some(raw) = self.overrides.get(&key) {
            let is_builtin = BUILTIN_FORMATTERS
                .iter()
                .any(|spec| spec.formatter_id.eq_ignore_ascii_case(raw.trim()));
            if !is_builtin {
                let parts: Vec<String> = raw.split_whitespace().map(str::to_owned).collect();
                if let Some((prog, args)) = parts.split_first() {
                    return Some((prog.clone(), args.to_vec()));
                }
            }
            if let Some(spec) = formatter_for_language(&key, Some(raw.trim())) {
                return Some((spec.executable.to_owned(), spec.build_args(file_path)));
            }
        }
        let spec = formatter_for_language(&key, None)?;
        Some((spec.executable.to_owned(), spec.build_args(file_path)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_lsp_and_formatter_configs_are_lightweight_and_off() {
        let lsp = LspLanguageConfig::default();
        assert!(!lsp.is_language_enabled(false, "rust"));
        assert!(lsp.is_language_enabled(true, "rust"));

        let fmt = FormatterConfig::default();
        assert!(!fmt.format_on_save);
        assert!(fmt.overrides.is_empty());
    }

    #[test]
    fn hydrates_disabled_languages_from_array_and_object_forms() {
        let jsonc = r#"{
            // comment preserved
            "lsp.disabledLanguages": ["Python", "lua"],
            "lsp.languages": {
                "java": { "enabled": false },
                "rust": { "enabled": true }
            }
        }"#;
        let mut cfg = LspLanguageConfig::hydrate_from_jsonc(jsonc);
        assert!(!cfg.is_language_enabled(true, "python"));
        assert!(!cfg.is_language_enabled(true, "lua"));
        assert!(!cfg.is_language_enabled(true, "java"));
        assert!(cfg.is_language_enabled(true, "rust"));
        assert_eq!(cfg.to_disabled_json_array(), "[\"java\", \"lua\", \"python\"]");
        cfg.set_language_enabled("python", true);
        assert!(cfg.is_language_enabled(true, "python"));
        cfg.set_language_enabled("go", false);
        assert!(!cfg.is_language_enabled(true, "go"));
    }

    #[test]
    fn hydrates_formatter_overrides_and_resolves_commands() {
        let jsonc = r#"{
            "editor.formatOnSave": true,
            "editor.formatters.python": "black",
            "editor.formatters.rust": "custom-rustfmt --check"
        }"#;
        let cfg = FormatterConfig::hydrate_from_jsonc(jsonc);
        assert!(cfg.format_on_save);
        assert_eq!(cfg.preferred_formatter_id("python").as_deref(), Some("black"));
        let (py_prog, py_args) = cfg
            .resolve_command_for_path("python", "main.py")
            .unwrap();
        assert_eq!(py_prog, "black");
        assert_eq!(py_args, vec!["--quiet", "-"]);
        let (rs_prog, rs_args) = cfg
            .resolve_command_for_path("rust", "lib.rs")
            .unwrap();
        assert_eq!(rs_prog, "custom-rustfmt");
        assert_eq!(rs_args, vec!["--check"]);
    }
}
