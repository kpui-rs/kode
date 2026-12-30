// @author kongweiguang
#![deny(unsafe_code)]

//! Bidirectional GUI-to-JSONC settings validation, per-key reset, and 5-tier provenance badges.

use std::collections::BTreeMap;

use super::schema::{SettingDefault, SettingKind, setting_spec};
use super::tiers::{ConfigTier5, TieredConfigMerger, TieredSettingValue};
use crate::workbench::jsonc::{JsonValue, JsonValueKind, JsoncParser};

/// One schema validation problem returned when validating raw JSONC or a GUI mutation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingValidationError {
    /// Dot-delimited configuration key (for example `"editor.fontSize"`).
    pub key: String,
    /// Concise human-readable diagnostic describing the schema mismatch.
    pub message: String,
}

/// Validates a raw JSONC document and returns `(parsed_map, validation_errors)`.
#[must_use]
pub fn validate_settings_jsonc(
    raw_jsonc: &str,
) -> (BTreeMap<String, JsonValue>, Vec<SettingValidationError>) {
    let mut errors = Vec::new();
    let parsed = match JsoncParser.parse(raw_jsonc) {
        Ok(value) => value,
        Err(err) => {
            errors.push(SettingValidationError {
                key: String::from("$root"),
                message: format!("invalid JSONC syntax: {err:?}"),
            });
            return (BTreeMap::new(), errors);
        }
    };
    let Some(obj) = parsed.as_object() else {
        errors.push(SettingValidationError {
            key: String::from("$root"),
            message: String::from("settings root must be a JSON object"),
        });
        return (BTreeMap::new(), errors);
    };
    let mut map = BTreeMap::new();
    for (key, value) in obj {
        if let Some(err) = validate_single_setting(key, value) {
            errors.push(err);
        }
        map.insert(key.clone(), value.clone());
    }
    (map, errors)
}

/// Validates one `(key, value)` entry against `BUILTIN_SETTING_SPECS` when registered.
#[must_use]
pub fn validate_single_setting(key: &str, value: &JsonValue) -> Option<SettingValidationError> {
    let spec = setting_spec(key)?;
    let valid = match spec.kind {
        SettingKind::Bool => matches!(value.kind(), JsonValueKind::Bool(_)),
        SettingKind::IntRange { min, max } => value
            .as_u64()
            .and_then(|n| i64::try_from(n).ok())
            .or_else(|| match value.kind() {
                JsonValueKind::Number(raw) => raw.parse::<i64>().ok(),
                _ => None,
            })
            .is_some_and(|n| n >= min && n <= max),
        SettingKind::Choice { options } => {
            value.as_str().is_some_and(|s| options.contains(&s))
                || value
                    .as_u64()
                    .is_some_and(|n| options.contains(&n.to_string().as_str()))
        }
        SettingKind::String | SettingKind::Path | SettingKind::Keymap | SettingKind::Secret => {
            matches!(value.kind(), JsonValueKind::String(_))
        }
        SettingKind::StringArray => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| item.as_str().is_some())),
        SettingKind::Object => matches!(value.kind(), JsonValueKind::Object(_)),
    };
    if valid {
        None
    } else {
        Some(SettingValidationError {
            key: key.to_owned(),
            message: format!("value does not satisfy schema for '{key}'"),
        })
    }
}

/// Returns the default `JsonValue` for `key` if defined in the built-in setting schema.
#[must_use]
pub fn default_setting_value(key: &str) -> Option<JsonValue> {
    let spec = setting_spec(key)?;
    let kind = match spec.default {
        SettingDefault::None => return None,
        SettingDefault::Bool(b) => JsonValueKind::Bool(b),
        SettingDefault::Int(n) => JsonValueKind::Number(n.to_string()),
        SettingDefault::Str(s) => JsonValueKind::String(s.to_owned()),
        SettingDefault::EmptyArray => JsonValueKind::Array(Vec::new()),
    };
    Some(JsonValue {
        kind,
        line: 0,
        column: 0,
    })
}

/// Resets `key` in a JSONC-backed settings map by removing any explicit override.
///
/// Removing the override lets lower tiers (`Default` or `Global`) win cleanly during the next
/// 5-tier merge while reporting whether an override was actually present.
pub fn reset_setting_override(overrides: &mut BTreeMap<String, JsonValue>, key: &str) -> bool {
    overrides.remove(key).is_some()
}

/// Formats the concise 5-tier provenance badge shown beside each GUI Settings row (`SG-01`).
#[must_use]
pub const fn setting_source_badge(tier: ConfigTier5) -> &'static str {
    tier.label()
}

/// Resolves one key's effective value and 5-tier origin badge across all supplied layers.
#[must_use]
pub fn resolve_setting_with_badge(
    layers: &[(ConfigTier5, BTreeMap<String, JsonValue>)],
    key: &str,
) -> Option<(TieredSettingValue, &'static str)> {
    let merged = TieredConfigMerger::merge(layers);
    let record = merged.get(key)?.clone();
    let badge = setting_source_badge(record.origin);
    Some((record, badge))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_tab_size_integer_and_confirm_close_running_validate_cleanly() {
        let raw = r#"{
            "workbench.theme": "dark",
            "editor.fontSize": 13,
            "editor.tabSize": 4,
            "editor.wordWrap": false,
            "editor.lineNumbers": true,
            "terminal.confirmClose": "running",
            "search.respectIgnoreFiles": true,
            "git.autoRefresh": true,
            "lsp.enabled": true,
            "plugins.autoActivate": false
        }"#;
        let (map, errors) = validate_settings_jsonc(raw);
        assert_eq!(map.len(), 10);
        assert!(errors.is_empty(), "unexpected validation errors: {errors:?}");
    }

    #[test]
    fn validates_jsonc_settings_and_reports_schema_errors() {
        let raw = r#"{
            // user comment preserved by JSONC parser
            "editor.fontSize": 13,
            "files.autoSave": "invalid_bool",
        }"#;
        let (map, errors) = validate_settings_jsonc(raw);
        assert_eq!(map.len(), 2);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].key, "files.autoSave");
    }

    #[test]
    fn validates_plugin_string_arrays_and_plugin_settings_object() {
        let valid = r#"{
            "plugins.enabled": ["ext-demo"],
            "plugins.disabled": [],
            "pluginSettings": {
                "ext-demo": {
                    "auto_format": true,
                    "mode": "balanced"
                }
            }
        }"#;
        let (map, errors) = validate_settings_jsonc(valid);
        assert_eq!(map.len(), 3);
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");

        let invalid = r#"{
            "plugins.enabled": 123,
            "plugins.disabled": ["ok", 42],
            "pluginSettings": ["not-an-object"]
        }"#;
        let (_, errors) = validate_settings_jsonc(invalid);
        assert_eq!(errors.len(), 3, "expected 3 errors, got: {errors:?}");
        assert_eq!(errors[0].key, "pluginSettings");
        assert_eq!(errors[1].key, "plugins.disabled");
        assert_eq!(errors[2].key, "plugins.enabled");

        let default_enabled = default_setting_value("plugins.enabled")
            .unwrap_or_else(|| panic!("missing default for plugins.enabled"));
        assert_eq!(default_enabled.as_array().map(<[_]>::len), Some(0));
    }

    #[test]
    fn reset_override_restores_default_and_provenance_badge_tracks_winner() {
        let mut defaults = BTreeMap::new();
        defaults.insert(
            "editor.fontSize".to_owned(),
            default_setting_value("editor.fontSize").unwrap_or(JsonValue {
                kind: JsonValueKind::Number("13".to_owned()),
                line: 0,
                column: 0,
            }),
        );
        let mut global = BTreeMap::new();
        global.insert(
            "editor.fontSize".to_owned(),
            JsonValue {
                kind: JsonValueKind::Number("15".to_owned()),
                line: 0,
                column: 0,
            },
        );

        let (val, badge) = resolve_setting_with_badge(
            &[
                (ConfigTier5::Default, defaults.clone()),
                (ConfigTier5::Global, global.clone()),
            ],
            "editor.fontSize",
        )
        .unwrap_or_else(|| panic!("expected resolved fontSize"));
        assert_eq!(val.value.as_u64(), Some(15));
        assert_eq!(badge, "Global");

        assert!(reset_setting_override(&mut global, "editor.fontSize"));
        let (_, reset_badge) = resolve_setting_with_badge(
            &[(ConfigTier5::Default, defaults), (ConfigTier5::Global, global)],
            "editor.fontSize",
        )
        .unwrap_or_else(|| panic!("expected default fontSize"));
        assert_eq!(reset_badge, "Default");
    }
}
