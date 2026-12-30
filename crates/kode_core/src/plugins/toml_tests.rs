// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for dotted nested array-of-tables parsing and TOML/JSON manifest parity.

use super::parse_toml;
use crate::plugins::{
    PluginContribution, PluginManifestError, PluginSettingFieldKind, parse_plugin_jsonc,
    parse_plugin_toml,
};

const DEMO_TOML: &str = r#"
schema_version = 1
id = "ext-demo"
name = "Ext Demo"
version = "0.2.0"
author = "kongweiguang"
capabilities = ["ui.contribution", "commands.register", "settings.section"]

[[commands]]
id = "ext-demo.ping"
title = "Ext Demo: Ping"

[[status_bar]]
id = "ext-demo.status"
text = "Ext: Ready"
tooltip = "Run Ext Demo ping"
alignment = "right"
priority = 20
command = "ext-demo.ping"

[[settings_sections]]
id = "options"
title = "Ext Demo Options"

[[settings_sections.fields]]
key = "auto_format"
title = "Auto Format"
description = "Enable automatic formatting on save."
type = "boolean"
default = true

[[settings_sections.fields]]
key = "mode"
title = "Mode"
description = "Select execution profile."
type = "enum"
options = ["fast", "balanced", "strict"]
default = "balanced"

[[settings_sections.fields]]
key = "endpoint_url"
title = "Endpoint URL"
description = "Custom remote endpoint."
type = "string"
default = "https://example.local"
"#;

const DEMO_JSON: &str = r#"{
    "schema_version": 1,
    "id": "ext-demo",
    "name": "Ext Demo",
    "version": "0.2.0",
    "author": "kongweiguang",
    "capabilities": ["ui.contribution", "commands.register", "settings.section"],
    "commands": [
        { "id": "ext-demo.ping", "title": "Ext Demo: Ping" }
    ],
    "status_bar": [
        {
            "id": "ext-demo.status",
            "text": "Ext: Ready",
            "tooltip": "Run Ext Demo ping",
            "alignment": "right",
            "priority": 20,
            "command": "ext-demo.ping"
        }
    ],
    "settings_sections": [
        {
            "id": "options",
            "title": "Ext Demo Options",
            "fields": [
                {
                    "key": "auto_format",
                    "title": "Auto Format",
                    "description": "Enable automatic formatting on save.",
                    "type": "boolean",
                    "default": true
                },
                {
                    "key": "mode",
                    "title": "Mode",
                    "description": "Select execution profile.",
                    "type": "enum",
                    "options": ["fast", "balanced", "strict"],
                    "default": "balanced"
                },
                {
                    "key": "endpoint_url",
                    "title": "Endpoint URL",
                    "description": "Custom remote endpoint.",
                    "type": "string",
                    "default": "https://example.local"
                }
            ]
        }
    ]
}"#;

#[test]
fn parses_nested_settings_sections_fields_with_full_json_parity() {
    let from_toml = parse_plugin_toml(DEMO_TOML).unwrap_or_else(|e| panic!("toml failed: {e}"));
    let from_json = parse_plugin_jsonc(DEMO_JSON).unwrap_or_else(|e| panic!("json failed: {e}"));
    assert_eq!(from_toml, from_json);

    let fields = from_toml
        .contributions
        .iter()
        .find_map(|c| match c {
            PluginContribution::SettingsSection { fields, .. } => Some(fields),
            _ => None,
        })
        .unwrap_or_else(|| panic!("settings section missing"));
    assert_eq!(fields.len(), 3);
    assert_eq!(fields[0].kind, PluginSettingFieldKind::Bool);
    assert_eq!(fields[0].default_value, "true");
    assert_eq!(
        fields[1].kind,
        PluginSettingFieldKind::Choice(vec![
            "fast".to_owned(),
            "balanced".to_owned(),
            "strict".to_owned(),
        ])
    );
    assert_eq!(fields[1].default_value, "balanced");
    assert_eq!(fields[2].kind, PluginSettingFieldKind::String);
    assert_eq!(fields[2].default_value, "https://example.local");
}

#[test]
fn attaches_nested_array_tables_to_most_recent_parent_element() {
    let raw = r#"
schema_version = 1
id = "multi-sec"
name = "Multi Section"

[[contributions.settings_sections]]
id = "first"
title = "First"

[[contributions.settings_sections.fields]]
key = "a"
type = "boolean"
default = false

[[contributions.settings_sections]]
id = "second"
title = "Second"

[[contributions.settings_sections.fields]]
key = "b"
type = "string"
default = "x"
"#;
    let manifest = parse_plugin_toml(raw).unwrap_or_else(|e| panic!("parse failed: {e}"));
    let sections: Vec<(&str, usize)> = manifest
        .contributions
        .iter()
        .filter_map(|c| match c {
            PluginContribution::SettingsSection { id, fields, .. } => {
                Some((id.as_str(), fields.len()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(sections, vec![("first", 1), ("second", 1)]);
}

#[test]
fn rejects_nested_array_table_under_empty_inline_array() {
    let raw = "items = []\n[[items.sub]]\nname = \"bad\"\n";
    assert!(matches!(
        parse_toml(raw),
        Err(PluginManifestError::ParseError(msg)) if msg.contains("no parent table entry")
    ));
}
