// @author kongweiguang
#![deny(unsafe_code)]

//! Persisted plugin enable/disable configuration hydrated from `settings.jsonc`.

use std::collections::BTreeSet;

#[path = "plugins_values.rs"]
mod values;
pub(crate) use values::{PluginSettingValue, PluginSettingsValues};

use kode_core::plugins::PluginConfigState;
use kode_core::workbench::{JsonValue, JsoncParser};

/// User preferences controlling which built-in, user, and workspace plugins are active.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PluginSettingsConfig {
    /// Lowercased plugin IDs explicitly disabled by the user (`"plugins.disabled"`).
    pub(crate) disabled: BTreeSet<String>,
    /// Lowercased plugin IDs explicitly enabled/approved by the user (`"plugins.enabled"`).
    pub(crate) enabled: BTreeSet<String>,
    /// Legacy startup flag preserved for compatibility (`"plugins.autoActivate"`).
    pub(crate) auto_activate: bool,
}

/// Whether enabling a plugin must record an explicit opt-in entry in `plugins.enabled`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginOptInPolicy {
    Standard,
    RequiresOptIn,
}

impl PluginSettingsConfig {
    /// Hydrates plugin enable/disable lists from JSONC without failing on unknown keys.
    #[must_use]
    pub(crate) fn hydrate_from_jsonc(source: &str) -> Self {
        let mut cfg = Self::default();
        let Ok(root) = JsoncParser.parse(source) else {
            return cfg;
        };
        if let Some(items) = root.get("plugins.disabled").and_then(JsonValue::as_array) {
            for item in items {
                if let Some(id) = item.as_str() {
                    let norm = id.trim().to_ascii_lowercase();
                    if !norm.is_empty() {
                        cfg.disabled.insert(norm);
                    }
                }
            }
        }
        if let Some(items) = root.get("plugins.enabled").and_then(JsonValue::as_array) {
            for item in items {
                if let Some(id) = item.as_str() {
                    let norm = id.trim().to_ascii_lowercase();
                    if !norm.is_empty() {
                        cfg.enabled.insert(norm);
                    }
                }
            }
        }
        if let Some(auto_act) = root.get("plugins.autoActivate").and_then(JsonValue::as_bool) {
            cfg.auto_activate = auto_act;
        }
        cfg
    }

    /// Updates enablement for `plugin_id` symmetrically across `disabled` and `enabled` lists.
    pub(crate) fn set_plugin_enabled(
        &mut self,
        plugin_id: &str,
        enable: bool,
        opt_in: PluginOptInPolicy,
    ) {
        let key = plugin_id.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        if enable {
            self.disabled.remove(&key);
            if opt_in == PluginOptInPolicy::RequiresOptIn {
                self.enabled.insert(key);
            }
        } else {
            self.enabled.remove(&key);
            self.disabled.insert(key);
        }
    }

    /// Converts this UI settings projection into the core `PluginRegistry` config contract.
    #[must_use]
    pub(crate) fn to_core_config(&self) -> PluginConfigState {
        PluginConfigState {
            disabled: self.disabled.clone(),
            enabled: self.enabled.clone(),
            auto_activate: self.auto_activate,
        }
    }

    /// Formats `disabled` as a deterministic JSON array literal for JSONC persistence.
    #[must_use]
    pub(crate) fn to_disabled_json_array(&self) -> String {
        format_json_string_array(&self.disabled)
    }

    /// Formats `enabled` as a deterministic JSON array literal for JSONC persistence.
    #[must_use]
    pub(crate) fn to_enabled_json_array(&self) -> String {
        format_json_string_array(&self.enabled)
    }
}

fn format_json_string_array(values: &BTreeSet<String>) -> String {
    let items: Vec<String> = values
        .iter()
        .map(|val| {
            let escaped = val.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{escaped}\"")
        })
        .collect();
    format!("[{}]", items.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hydrates_and_toggles_plugin_disabled_and_enabled_lists() {
        let jsonc = r#"{
            // comment preserved
            "plugins.autoActivate": true,
            "plugins.disabled": ["Hello-Ext", "kode.git"],
            "plugins.enabled": ["ws.tool"]
        }"#;
        let mut cfg = PluginSettingsConfig::hydrate_from_jsonc(jsonc);
        assert!(cfg.auto_activate);
        assert!(cfg.disabled.contains("hello-ext"));
        assert!(cfg.disabled.contains("kode.git"));
        assert!(cfg.enabled.contains("ws.tool"));

        cfg.set_plugin_enabled("hello-ext", true, PluginOptInPolicy::Standard);
        assert!(!cfg.disabled.contains("hello-ext"));
        assert_eq!(cfg.to_disabled_json_array(), "[\"kode.git\"]");

        cfg.set_plugin_enabled("ws.tool", false, PluginOptInPolicy::RequiresOptIn);
        assert!(!cfg.enabled.contains("ws.tool"));
        assert!(cfg.disabled.contains("ws.tool"));
        assert_eq!(cfg.to_enabled_json_array(), "[]");
    }
}
