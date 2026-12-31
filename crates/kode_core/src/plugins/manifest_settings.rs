// @author kongweiguang
#![deny(unsafe_code)]

//! Settings-section and flat `[[contributes.settings]]` manifest parsing helpers.

use super::manifest::Node;
use super::types::{
    PluginContribution, PluginManifestError, PluginSettingField, PluginSettingFieldKind,
};

/// Collects structured `[[settings_sections]]` entries with nested `fields` arrays.
pub(super) fn collect_settings_sections(
    node: Option<&Node>,
    out: &mut Vec<PluginContribution>,
) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else {
        return Ok(());
    };
    for item in items {
        let mut fields = Vec::new();
        if let Some(raw_fields) = item.get("fields").and_then(Node::as_array) {
            for field in raw_fields {
                fields.push(parse_setting_field(field)?);
            }
        }
        out.push(PluginContribution::SettingsSection {
            id: required_str(item, "id")?,
            title: required_str(item, "title")?,
            fields,
        });
    }
    Ok(())
}

/// Collects flat `[[settings]]` / `[[contributes.settings]]` items into one plugin-scoped section.
pub(super) fn collect_flat_settings(
    plugin_id: &str,
    nodes: [Option<&Node>; 3],
    out: &mut Vec<PluginContribution>,
) -> Result<(), PluginManifestError> {
    let mut fields = Vec::new();
    for node in nodes {
        let Some(items) = node.and_then(Node::as_array) else {
            continue;
        };
        for item in items {
            if item.get("fields").and_then(Node::as_array).is_some() {
                let mut sec_fields = Vec::new();
                if let Some(raw_fields) = item.get("fields").and_then(Node::as_array) {
                    for field in raw_fields {
                        sec_fields.push(parse_setting_field(field)?);
                    }
                }
                out.push(PluginContribution::SettingsSection {
                    id: required_str(item, "id")?,
                    title: required_str(item, "title")?,
                    fields: sec_fields,
                });
            } else {
                fields.push(parse_setting_field(item)?);
            }
        }
    }
    if !fields.is_empty() {
        out.push(PluginContribution::SettingsSection {
            id: format!("{plugin_id}.default"),
            title: "Settings".to_owned(),
            fields,
        });
    }
    Ok(())
}

fn parse_setting_field(field: &Node) -> Result<PluginSettingField, PluginManifestError> {
    let kind_str = opt_str(field, "type").unwrap_or_else(|| "string".to_owned());
    let kind = match kind_str.to_ascii_lowercase().as_str() {
        "bool" | "boolean" => PluginSettingFieldKind::Bool,
        "int" | "integer" => PluginSettingFieldKind::Int,
        "choice" | "enum" => PluginSettingFieldKind::Choice(str_vec(field.get("options"))),
        _ => PluginSettingFieldKind::String,
    };
    let key = required_str(field, "key")?;
    let title = opt_str(field, "title").unwrap_or_else(|| key.clone());
    Ok(PluginSettingField {
        key,
        title,
        description: opt_str(field, "description").unwrap_or_default(),
        kind,
        default_value: scalar_default_str(field.get("default")),
    })
}

/// Converts TOML/JSON scalar defaults (`bool`, `int`, or `string`) into canonical text.
fn scalar_default_str(node: Option<&Node>) -> String {
    let Some(node) = node else {
        return String::new();
    };
    if let Some(s) = node.as_str() {
        return s.trim().to_owned();
    }
    if let Some(b) = node.as_bool() {
        return if b { "true" } else { "false" }.to_owned();
    }
    if let Some(n) = node.as_i64() {
        return n.to_string();
    }
    String::new()
}

fn required_str(node: &Node, field: &'static str) -> Result<String, PluginManifestError> {
    opt_str(node, field).ok_or(PluginManifestError::MissingField(field))
}

fn opt_str(node: &Node, field: &str) -> Option<String> {
    node.get(field)
        .and_then(Node::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn str_vec(node: Option<&Node>) -> Vec<String> {
    node.and_then(Node::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Node::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
