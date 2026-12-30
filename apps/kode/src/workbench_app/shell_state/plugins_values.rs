// @author kongweiguang
#![deny(unsafe_code)]

//! Typed per-plugin setting values persisted under `"pluginSettings"` in `settings.jsonc`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use kode_core::plugins::{PluginSettingField, PluginSettingFieldKind};
use kode_core::workbench::{JsonValue, JsonValueKind, JsoncParser};

/// Validated scalar value stored under `"pluginSettings": { "<plugin_id>": { "<key>": <val> } }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PluginSettingValue {
    Bool(bool),
    String(String),
    Int(i64),
}

impl PluginSettingValue {
    /// Formats this scalar value as a strict JSON literal.
    #[must_use]
    pub(crate) fn to_json_literal(&self) -> String {
        match self {
            Self::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
            Self::Int(n) => n.to_string(),
            Self::String(s) => quote_json_string(s),
        }
    }

    /// Formats this scalar value for concise display in UI controls.
    #[must_use]
    pub(crate) fn to_display_string(&self) -> String {
        match self {
            Self::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
            Self::Int(n) => n.to_string(),
            Self::String(s) => s.clone(),
        }
    }

    /// Returns the boolean when this value matches `Bool`.
    #[must_use]
    pub(crate) const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns the integer when this value matches `Int`.
    #[must_use]
    pub(crate) const fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns the string slice when this value matches `String`.
    #[must_use]
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// Nested map of user-overridden plugin settings hydrated cleanly from `settings.jsonc`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PluginSettingsValues {
    entries: BTreeMap<String, BTreeMap<String, PluginSettingValue>>,
}

impl PluginSettingsValues {
    /// Hydrates `"pluginSettings"` from JSONC, ignoring non-object or unsupported entries safely.
    #[must_use]
    pub(crate) fn hydrate_from_jsonc(source: &str) -> Self {
        let mut out = Self::default();
        let Ok(root) = JsoncParser.parse(source) else {
            return out;
        };
        let Some(plugins_obj) = root.get("pluginSettings").and_then(JsonValue::as_object) else {
            return out;
        };
        for (plugin_id, fields_val) in plugins_obj {
            let pid = plugin_id.trim();
            let Some(fields_obj) = fields_val.as_object() else {
                continue;
            };
            if pid.is_empty() {
                continue;
            }
            let mut parsed_fields = BTreeMap::new();
            for (key, val) in fields_obj {
                let trimmed_key = key.trim();
                if trimmed_key.is_empty() {
                    continue;
                }
                if let Some(scalar) = json_to_scalar(val) {
                    parsed_fields.insert(trimmed_key.to_owned(), scalar);
                }
            }
            if !parsed_fields.is_empty() {
                out.entries.insert(pid.to_owned(), parsed_fields);
            }
        }
        out
    }

    /// Computes the effective value validated against `field.kind`, falling back to its default.
    #[must_use]
    pub(crate) fn resolve(
        &self,
        plugin_id: &str,
        field: &PluginSettingField,
    ) -> PluginSettingValue {
        if let Some(stored) = self.entries.get(plugin_id).and_then(|m| m.get(&field.key))
            && matches_schema(stored, &field.kind)
        {
            return stored.clone();
        }
        default_value_for_field(field)
    }

    /// Returns whether the stored value currently differs from the field's schema default.
    #[must_use]
    pub(crate) fn is_modified(&self, plugin_id: &str, field: &PluginSettingField) -> bool {
        self.resolve(plugin_id, field) != default_value_for_field(field)
    }

    /// Stores a user-modified override, pruning entries that match the schema default.
    pub(crate) fn set_value(
        &mut self,
        plugin_id: &str,
        field: &PluginSettingField,
        value: PluginSettingValue,
    ) {
        if !matches_schema(&value, &field.kind) {
            return;
        }
        if value == default_value_for_field(field) {
            self.reset_field(plugin_id, &field.key);
            return;
        }
        self.entries
            .entry(plugin_id.to_owned())
            .or_default()
            .insert(field.key.clone(), value);
    }

    /// Removes one overridden field and prunes its parent plugin map when empty.
    pub(crate) fn reset_field(&mut self, plugin_id: &str, key: &str) {
        let remove_plugin = if let Some(map) = self.entries.get_mut(plugin_id) {
            map.remove(key);
            map.is_empty()
        } else {
            false
        };
        if remove_plugin {
            self.entries.remove(plugin_id);
        }
    }

    /// Removes every overridden setting for one plugin.
    pub(crate) fn reset_plugin(&mut self, plugin_id: &str) {
        self.entries.remove(plugin_id);
    }

    /// Returns whether any field for `plugin_id` has a stored override.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Formats the nested overrides map as a deterministic strict JSON object literal.
    #[must_use]
    pub(crate) fn to_json_literal(&self) -> String {
        let mut out = String::from("{");
        for (p_idx, (plugin_id, fields)) in self.entries.iter().enumerate() {
            if p_idx > 0 {
                out.push_str(", ");
            }
            out.push_str(&quote_json_string(plugin_id));
            out.push_str(": {");
            for (f_idx, (key, value)) in fields.iter().enumerate() {
                if f_idx > 0 {
                    out.push_str(", ");
                }
                out.push_str(&quote_json_string(key));
                out.push_str(": ");
                out.push_str(&value.to_json_literal());
            }
            out.push('}');
        }
        out.push('}');
        out
    }
}

/// Derives the typed default value declared on a plugin setting schema field.
#[must_use]
pub(crate) fn default_value_for_field(field: &PluginSettingField) -> PluginSettingValue {
    match &field.kind {
        PluginSettingFieldKind::Bool => {
            PluginSettingValue::Bool(field.default_value.eq_ignore_ascii_case("true"))
        }
        PluginSettingFieldKind::Int => {
            PluginSettingValue::Int(field.default_value.trim().parse::<i64>().unwrap_or(0))
        }
        PluginSettingFieldKind::Choice(options) => {
            if options.is_empty() || options.iter().any(|opt| opt == &field.default_value) {
                PluginSettingValue::String(field.default_value.clone())
            } else {
                PluginSettingValue::String(options.first().cloned().unwrap_or_default())
            }
        }
        PluginSettingFieldKind::String => PluginSettingValue::String(field.default_value.clone()),
    }
}

fn matches_schema(value: &PluginSettingValue, kind: &PluginSettingFieldKind) -> bool {
    match (value, kind) {
        (PluginSettingValue::Bool(_), PluginSettingFieldKind::Bool)
        | (PluginSettingValue::Int(_), PluginSettingFieldKind::Int)
        | (PluginSettingValue::String(_), PluginSettingFieldKind::String) => true,
        (PluginSettingValue::String(s), PluginSettingFieldKind::Choice(options)) => {
            options.is_empty() || options.iter().any(|opt| opt == s)
        }
        _ => false,
    }
}

fn json_to_scalar(val: &JsonValue) -> Option<PluginSettingValue> {
    match val.kind() {
        JsonValueKind::Bool(b) => Some(PluginSettingValue::Bool(*b)),
        JsonValueKind::String(s) => Some(PluginSettingValue::String(s.clone())),
        JsonValueKind::Number(raw) => raw.parse::<i64>().ok().map(PluginSettingValue::Int),
        JsonValueKind::Array(_) | JsonValueKind::Object(_) | JsonValueKind::Null | _ => None,
    }
}

/// Escapes arbitrary strings cleanly for strict JSON persistence.
pub(crate) fn quote_json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len().saturating_add(2));
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c <= '\u{001f}' => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bool_field() -> PluginSettingField {
        PluginSettingField {
            key: "auto_lint".into(),
            title: "Auto Lint".into(),
            description: String::new(),
            kind: PluginSettingFieldKind::Bool,
            default_value: "false".into(),
        }
    }

    fn enum_field() -> PluginSettingField {
        PluginSettingField {
            key: "mode".into(),
            title: "Mode".into(),
            description: String::new(),
            kind: PluginSettingFieldKind::Choice(vec!["fast".into(), "strict".into()]),
            default_value: "fast".into(),
        }
    }

    fn str_field() -> PluginSettingField {
        PluginSettingField {
            key: "endpoint".into(),
            title: "Endpoint".into(),
            description: String::new(),
            kind: PluginSettingFieldKind::String,
            default_value: "https://a".into(),
        }
    }

    #[test]
    fn validates_types_ignores_malformed_entries_and_prunes_defaults() {
        let jsonc = r#"{
            // preserve comment
            "pluginSettings": {
                "acme": {
                    "auto_lint": true,
                    "mode": "invalid-choice",
                    "endpoint": "https://b\n\"q\"",
                    "ignored_arr": [1, 2]
                },
                "bad_plugin": "not-an-object"
            }
        }"#;
        let mut vals = PluginSettingsValues::hydrate_from_jsonc(jsonc);
        assert_eq!(vals.resolve("acme", &bool_field()), PluginSettingValue::Bool(true));
        // Unknown enum choice safely falls back to schema default.
        assert_eq!(vals.resolve("acme", &enum_field()), PluginSettingValue::String("fast".into()));
        assert_eq!(vals.resolve("acme", &str_field()), PluginSettingValue::String("https://b\n\"q\"".into()));

        vals.set_value("acme", &bool_field(), PluginSettingValue::Bool(false));
        assert!(!vals.is_modified("acme", &bool_field()));
        vals.set_value("acme", &enum_field(), PluginSettingValue::String("strict".into()));
        let literal = vals.to_json_literal();
        let rehydrated = PluginSettingsValues::hydrate_from_jsonc(&format!(
            "{{ \"pluginSettings\": {literal} }}"
        ));
        assert_eq!(rehydrated.resolve("acme", &enum_field()), PluginSettingValue::String("strict".into()));
        assert_eq!(rehydrated.resolve("acme", &bool_field()), PluginSettingValue::Bool(false));
        assert_eq!(rehydrated.resolve("acme", &str_field()), PluginSettingValue::String("https://b\n\"q\"".into()));

        vals.reset_plugin("acme");
        assert!(vals.is_empty());
        assert_eq!(vals.to_json_literal(), "{}");
    }
}
