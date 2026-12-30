// @author kongweiguang
#![deny(unsafe_code)]

//! Unified manifest loader supporting both `plugin.toml` and `plugin.json`/`kode-plugin.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::contributions::{DockSlot, StatusbarAlignment};
use crate::workbench::jsonc::{JsonValue, JsonValueKind, JsoncParser};

use super::toml::{TomlValue, parse_toml};
use super::types::{
    ContextMenuTarget, MAX_PLUGIN_MANIFEST_BYTES, PLUGIN_SCHEMA_VERSION, PluginCapability,
    PluginContribution, PluginId, PluginManifest, PluginManifestError, PluginSettingField,
    PluginSettingFieldKind, validate_safe_contribution_id, validate_safe_relative_path,
};

/// Internal uniform representation decoupling TOML and JSONC decoding from validation.
#[derive(Clone, Debug)]
enum Node {
    String(String),
    Bool(bool),
    Int(i64),
    Array(Vec<Self>),
    Map(BTreeMap<String, Self>),
    Null,
}

impl Node {
    fn from_toml(value: TomlValue) -> Self {
        match value {
            TomlValue::String(s) => Self::String(s),
            TomlValue::Bool(b) => Self::Bool(b),
            TomlValue::Int(n) => Self::Int(n),
            TomlValue::Array(items) => Self::Array(items.into_iter().map(Self::from_toml).collect()),
            TomlValue::Table(map) => Self::Map(
                map.into_iter()
                    .map(|(k, v)| (k, Self::from_toml(v)))
                    .collect(),
            ),
        }
    }

    fn from_json(value: &JsonValue) -> Self {
        match value.kind() {
            JsonValueKind::String(s) => Self::String(s.clone()),
            JsonValueKind::Bool(b) => Self::Bool(*b),
            JsonValueKind::Number(n) => n.parse::<i64>().map_or(Self::Null, Self::Int),
            JsonValueKind::Array(items) => Self::Array(items.iter().map(Self::from_json).collect()),
            JsonValueKind::Object(map) => Self::Map(
                map.iter()
                    .map(|(k, v)| (k.clone(), Self::from_json(v)))
                    .collect(),
            ),
            JsonValueKind::Null => Self::Null,
        }
    }

    fn as_str(&self) -> Option<&str> { match self { Self::String(s) => Some(s.as_str()), _ => None } }
    fn as_bool(&self) -> Option<bool> { match self { Self::Bool(b) => Some(*b), _ => None } }
    fn as_i64(&self) -> Option<i64> { match self { Self::Int(n) => Some(*n), _ => None } }
    fn as_array(&self) -> Option<&[Self]> { match self { Self::Array(items) => Some(items.as_slice()), _ => None } }
    fn as_map(&self) -> Option<&BTreeMap<String, Self>> { match self { Self::Map(map) => Some(map), _ => None } }
    fn get(&self, key: &str) -> Option<&Self> { self.as_map().and_then(|map| map.get(key)) }
}

/// Parses and validates a `plugin.toml` manifest string (BOM-safe).
pub fn parse_plugin_toml(raw: &str) -> Result<PluginManifest, PluginManifestError> {
    let table = parse_toml(raw)?;
    let root = Node::Map(
        table
            .into_iter()
            .map(|(k, v)| (k, Node::from_toml(v)))
            .collect(),
    );
    let manifest = build_manifest(&root)?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

/// Parses and validates a `plugin.json` / `kode-plugin.json` manifest string via `JsoncParser`.
pub fn parse_plugin_jsonc(raw: &str) -> Result<PluginManifest, PluginManifestError> {
    let source = crate::decode_text_input(raw);
    if source.len() > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(PluginManifestError::SizeLimitExceeded {
            bytes: source.len(),
            limit: MAX_PLUGIN_MANIFEST_BYTES,
        });
    }
    let parsed = JsoncParser
        .parse(source)
        .map_err(|err| PluginManifestError::ParseError(format!("{err:?}")))?;
    let root = Node::from_json(&parsed);
    let manifest = build_manifest(&root)?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

/// Reads, enforces size bounds, parses, and validates a manifest file from disk.
pub fn parse_plugin_manifest_file(path: &Path) -> Result<PluginManifest, PluginManifestError> {
    let meta = fs::metadata(path).map_err(|err| PluginManifestError::Io(err.to_string()))?;
    if meta.len() as usize > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(PluginManifestError::SizeLimitExceeded {
            bytes: meta.len() as usize,
            limit: MAX_PLUGIN_MANIFEST_BYTES,
        });
    }
    let raw = fs::read_to_string(path).map_err(|err| PluginManifestError::Io(err.to_string()))?;
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("toml") => parse_plugin_toml(&raw),
        _ => parse_plugin_jsonc(&raw),
    }
}

/// Validates schema version, identifiers, duplicate contributions, and relative resource paths.
pub fn validate_manifest(manifest: &PluginManifest) -> Result<(), PluginManifestError> {
    if manifest.schema_version != PLUGIN_SCHEMA_VERSION {
        return Err(PluginManifestError::UnsupportedSchemaVersion(
            manifest.schema_version,
        ));
    }
    PluginId::parse(manifest.id.as_str())?;
    if manifest.name.trim().is_empty() {
        return Err(PluginManifestError::MissingField("name"));
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for contrib in &manifest.contributions {
        let key = match contrib {
            PluginContribution::Command { id, .. } => {
                validate_safe_contribution_id(id)?;
                format!("command:{id}")
            }
            PluginContribution::Panel { id, .. } => {
                validate_safe_contribution_id(id)?;
                format!("panel:{id}")
            }
            PluginContribution::StatusBarItem { id, .. } => {
                validate_safe_contribution_id(id)?;
                format!("statusbar:{id}")
            }
            PluginContribution::ContextMenuItem { id, .. } => {
                validate_safe_contribution_id(id)?;
                format!("menu:{id}")
            }
            PluginContribution::Language {
                id,
                tab_size,
                syntax_query_path,
                ..
            } => {
                validate_safe_contribution_id(id)?;
                if !(1..=16).contains(tab_size) {
                    return Err(PluginManifestError::ParseError(format!(
                        "language `{id}` tab_size must be 1..=16"
                    )));
                }
                if let Some(rel) = syntax_query_path {
                    validate_safe_relative_path(rel)?;
                }
                format!("language:{id}")
            }
            PluginContribution::LspServer { server_name, .. } => {
                validate_safe_contribution_id(server_name)?;
                format!("lsp:{server_name}")
            }
            PluginContribution::Formatter { formatter_id, .. } => {
                validate_safe_contribution_id(formatter_id)?;
                format!("formatter:{formatter_id}")
            }
            PluginContribution::Theme { id, path, .. } => {
                validate_safe_contribution_id(id)?;
                validate_safe_relative_path(path)?;
                format!("theme:{id}")
            }
            PluginContribution::SettingsSection { id, fields, .. } => {
                validate_safe_contribution_id(id)?;
                for field in fields {
                    validate_safe_contribution_id(&field.key)?;
                }
                format!("settings:{id}")
            }
        };
        if !seen.insert(key.clone()) {
            return Err(PluginManifestError::DuplicateContribution(key));
        }
    }
    Ok(())
}

fn build_manifest(root: &Node) -> Result<PluginManifest, PluginManifestError> {
    let schema_version = root
        .get("schema_version")
        .and_then(Node::as_i64)
        .unwrap_or(i64::from(PLUGIN_SCHEMA_VERSION));
    let schema_version = u32::try_from(schema_version).map_err(|_| {
        PluginManifestError::ParseError("schema_version must be non-negative".to_owned())
    })?;
    let id = PluginId::parse(&required_str(root, "id")?)?;
    let name = required_str(root, "name")?;
    let version = opt_str(root, "version").unwrap_or_else(|| "0.1.0".to_owned());
    let description = opt_str(root, "description").unwrap_or_default();
    let author = opt_str(root, "author").unwrap_or_default();
    let capabilities = parse_capabilities(root.get("capabilities"))?;
    let mut contributions = Vec::new();
    let nested = root.get("contributions");
    collect_commands(root.get("commands"), &mut contributions)?;
    collect_commands(nested.and_then(|n| n.get("commands")), &mut contributions)?;
    collect_panels(root.get("panels"), &mut contributions)?;
    collect_panels(nested.and_then(|n| n.get("panels")), &mut contributions)?;
    collect_status_items(root.get("status_bar_items"), &mut contributions)?;
    collect_status_items(root.get("status_bar"), &mut contributions)?;
    collect_status_items(nested.and_then(|n| n.get("status_bar_items")), &mut contributions)?;
    collect_context_menus(root.get("context_menu_items"), &mut contributions)?;
    collect_context_menus(root.get("context_menus"), &mut contributions)?;
    collect_context_menus(nested.and_then(|n| n.get("context_menu_items")), &mut contributions)?;
    collect_languages(root.get("languages"), &mut contributions)?;
    collect_languages(nested.and_then(|n| n.get("languages")), &mut contributions)?;
    collect_lsp_servers(root.get("lsp_servers"), &mut contributions)?;
    collect_lsp_servers(nested.and_then(|n| n.get("lsp_servers")), &mut contributions)?;
    collect_formatters(root.get("formatters"), &mut contributions)?;
    collect_formatters(nested.and_then(|n| n.get("formatters")), &mut contributions)?;
    collect_themes(root.get("themes"), &mut contributions)?;
    collect_themes(nested.and_then(|n| n.get("themes")), &mut contributions)?;
    collect_settings_sections(root.get("settings_sections"), &mut contributions)?;
    collect_settings_sections(nested.and_then(|n| n.get("settings_sections")), &mut contributions)?;

    Ok(PluginManifest {
        schema_version,
        id,
        name,
        version,
        description,
        author,
        capabilities,
        contributions,
    })
}

fn parse_capabilities(node: Option<&Node>) -> Result<Vec<PluginCapability>, PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(raw) = item.as_str() else {
            return Err(PluginManifestError::ParseError(
                "capabilities entries must be strings".to_owned(),
            ));
        };
        let cap = PluginCapability::from_manifest_str(raw)
            .ok_or_else(|| PluginManifestError::UnknownCapability(raw.to_owned()))?;
        if !out.contains(&cap) {
            out.push(cap);
        }
    }
    Ok(out)
}

fn collect_commands(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        out.push(PluginContribution::Command {
            id: required_str(item, "id")?,
            title: required_str(item, "title")?,
            category: opt_str(item, "category").unwrap_or_else(|| "Extensions".to_owned()),
            icon: opt_str(item, "icon"),
            when_expr: opt_str(item, "when"),
            keywords: str_vec(item.get("keywords")),
        });
    }
    Ok(())
}

fn collect_panels(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        let slot = match opt_str(item, "default_slot")
            .unwrap_or_else(|| "left_bottom".to_owned())
            .to_ascii_lowercase()
            .as_str()
        {
            "left_top" => DockSlot::LeftTop,
            "right_top" => DockSlot::RightTop,
            "right_bottom" => DockSlot::RightBottom,
            "bottom" => DockSlot::Bottom,
            _ => DockSlot::LeftBottom,
        };
        out.push(PluginContribution::Panel {
            id: required_str(item, "id")?,
            title: required_str(item, "title")?,
            icon_id: opt_str(item, "icon").unwrap_or_else(|| "extension".to_owned()),
            default_slot: slot,
            order: item.get("order").and_then(Node::as_i64).unwrap_or(100) as i32,
            closable: item.get("closable").and_then(Node::as_bool).unwrap_or(true),
        });
    }
    Ok(())
}

fn collect_status_items(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        let alignment = match opt_str(item, "alignment")
            .unwrap_or_else(|| "right".to_owned())
            .to_ascii_lowercase()
            .as_str()
        {
            "left" => StatusbarAlignment::Left,
            _ => StatusbarAlignment::Right,
        };
        out.push(PluginContribution::StatusBarItem {
            id: required_str(item, "id")?,
            text: required_str(item, "text")?,
            tooltip: opt_str(item, "tooltip").unwrap_or_default(),
            alignment,
            priority: item.get("priority").and_then(Node::as_i64).unwrap_or(100) as i32,
            command_id: opt_str(item, "command_id"),
            hideable: item.get("hideable").and_then(Node::as_bool).unwrap_or(true),
        });
    }
    Ok(())
}

fn collect_context_menus(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        let target_raw = opt_str(item, "menu").unwrap_or_else(|| "editor".to_owned());
        let menu = ContextMenuTarget::from_manifest_str(&target_raw).ok_or_else(|| {
            PluginManifestError::ParseError(format!("unknown context menu target `{target_raw}`"))
        })?;
        out.push(PluginContribution::ContextMenuItem {
            id: required_str(item, "id")?,
            menu,
            command_id: required_str(item, "command_id")?,
            title: required_str(item, "title")?,
            group: opt_str(item, "group").unwrap_or_else(|| "extensions".to_owned()),
            order: item.get("order").and_then(Node::as_i64).unwrap_or(100) as i32,
            when_expr: opt_str(item, "when"),
        });
    }
    Ok(())
}

fn collect_languages(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        let tab = item.get("tab_size").and_then(Node::as_i64).unwrap_or(4);
        let tab_size = u8::try_from(tab).unwrap_or(0);
        let block_comment = match (opt_str(item, "block_comment_start"), opt_str(item, "block_comment_end")) {
            (Some(start), Some(end)) => Some((start, end)),
            _ => None,
        };
        out.push(PluginContribution::Language {
            id: required_str(item, "id")?,
            display_name: opt_str(item, "display_name").unwrap_or_else(|| opt_str(item, "id").unwrap_or_default()),
            extensions: str_vec(item.get("extensions")),
            file_names: str_vec(item.get("file_names")),
            line_comments: str_vec(item.get("line_comments")),
            block_comment,
            tab_size,
            syntax_query_path: opt_str(item, "syntax_query_path"),
        });
    }
    Ok(())
}

fn collect_lsp_servers(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        let server_name = required_str(item, "server_name")?;
        let display_label = opt_str(item, "display_label").unwrap_or_else(|| server_name.clone());
        out.push(PluginContribution::LspServer {
            server_name,
            display_label,
            languages: str_vec(item.get("languages")),
            executables: str_vec(item.get("executables")),
            args: str_vec(item.get("args")),
            install_hint: opt_str(item, "install_hint").unwrap_or_default(),
            config_section: opt_str(item, "config_section"),
        });
    }
    Ok(())
}

fn collect_formatters(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        let formatter_id = required_str(item, "formatter_id")?;
        let display_label = opt_str(item, "display_label").unwrap_or_else(|| formatter_id.clone());
        out.push(PluginContribution::Formatter {
            formatter_id,
            display_label,
            languages: str_vec(item.get("languages")),
            executable: required_str(item, "executable")?,
            args: str_vec(item.get("args")),
            stdin_mode: opt_str(item, "stdin_mode").unwrap_or_else(|| "plain".to_owned()),
        });
    }
    Ok(())
}

fn collect_themes(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        out.push(PluginContribution::Theme {
            id: required_str(item, "id")?,
            label: required_str(item, "label")?,
            path: required_str(item, "path")?,
        });
    }
    Ok(())
}

fn collect_settings_sections(node: Option<&Node>, out: &mut Vec<PluginContribution>) -> Result<(), PluginManifestError> {
    let Some(items) = node.and_then(Node::as_array) else { return Ok(()); };
    for item in items {
        let mut fields = Vec::new();
        if let Some(raw_fields) = item.get("fields").and_then(Node::as_array) {
            for field in raw_fields {
                let kind_str = opt_str(field, "type").unwrap_or_else(|| "string".to_owned());
                let kind = match kind_str.to_ascii_lowercase().as_str() {
                    "bool" | "boolean" => PluginSettingFieldKind::Bool,
                    "int" | "integer" => PluginSettingFieldKind::Int,
                    "choice" | "enum" => PluginSettingFieldKind::Choice(str_vec(field.get("options"))),
                    _ => PluginSettingFieldKind::String,
                };
                fields.push(PluginSettingField {
                    key: required_str(field, "key")?,
                    title: required_str(field, "title")?,
                    description: opt_str(field, "description").unwrap_or_default(),
                    kind,
                    default_value: opt_str(field, "default").unwrap_or_default(),
                });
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
