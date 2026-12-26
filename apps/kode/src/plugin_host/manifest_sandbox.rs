// @author kongweiguang
#![deny(unsafe_code)]

//! Declarative plugin manifest parser and capability allowlist sandbox (zero `serde_json`).
//!
//! Permits UI-only declarative contributions (`commands`, `themes`) while strictly rejecting
//! unauthorized filesystem, process, or network capabilities before any extension activates.

use kode_core::workbench::jsonc::{JsonValue, JsoncParser};

/// Safe declarative command contribution declared by a plugin manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestCommand {
    pub id: String,
    pub title: String,
}

/// Safe declarative theme contribution declared by a plugin manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestTheme {
    pub id: String,
    pub label: String,
    pub path: String,
}

/// Parsed declarative extension manifest validated by [`validate_manifest_sandbox`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub commands: Vec<ManifestCommand>,
    pub themes: Vec<ManifestTheme>,
    pub capabilities: Vec<String>,
}

/// Error returned when a manifest is malformed or requests an unauthorized capability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestSandboxError {
    InvalidJsonc(String),
    MissingField(&'static str),
    InvalidThemePath(String),
    UnauthorizedCapability(String),
}

/// Parses a JSONC plugin manifest into [`PluginManifest`].
pub fn parse_plugin_manifest(raw_jsonc: &str) -> Result<PluginManifest, ManifestSandboxError> {
    let root = JsoncParser
        .parse(raw_jsonc)
        .map_err(|err| ManifestSandboxError::InvalidJsonc(format!("{err:?}")))?;
    let Some(obj) = root.as_object() else {
        return Err(ManifestSandboxError::InvalidJsonc(
            "manifest root must be an object".to_owned(),
        ));
    };
    let id = required_str(obj.get("id"), "id")?;
    let name = required_str(obj.get("name"), "name")?;
    let version = obj
        .get("version")
        .and_then(JsonValue::as_str)
        .unwrap_or("0.1.0")
        .to_owned();
    let commands = parse_commands(obj.get("commands"));
    let themes = parse_themes(obj.get("themes"));
    let capabilities = obj
        .get("capabilities")
        .and_then(JsonValue::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(JsonValue::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Ok(PluginManifest {
        id,
        name,
        version,
        commands,
        themes,
        capabilities,
    })
}

/// Enforces the capability allowlist and safe relative theme paths before registration.
pub fn validate_manifest_sandbox(
    manifest: &PluginManifest,
    granted_capabilities: &[&str],
) -> Result<(), ManifestSandboxError> {
    for theme in &manifest.themes {
        if theme.path.contains("..")
            || theme.path.starts_with('/')
            || theme.path.starts_with('\\')
            || theme.path.contains(':')
        {
            return Err(ManifestSandboxError::InvalidThemePath(theme.path.clone()));
        }
    }
    for cap in &manifest.capabilities {
        let is_ui_only = cap.starts_with("ui.") || cap == "commands.register";
        let is_granted = granted_capabilities.iter().any(|g| g == cap);
        if !is_ui_only && !is_granted {
            return Err(ManifestSandboxError::UnauthorizedCapability(cap.clone()));
        }
    }
    Ok(())
}

fn required_str(value: Option<&JsonValue>, field: &'static str) -> Result<String, ManifestSandboxError> {
    value
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or(ManifestSandboxError::MissingField(field))
}

fn parse_commands(value: Option<&JsonValue>) -> Vec<ManifestCommand> {
    let Some(items) = value.and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|raw| {
            let obj = raw.as_object()?;
            let id = obj.get("id")?.as_str()?.trim();
            let title = obj.get("title")?.as_str()?.trim();
            (!id.is_empty() && !title.is_empty()).then(|| ManifestCommand {
                id: id.to_owned(),
                title: title.to_owned(),
            })
        })
        .collect()
}

fn parse_themes(value: Option<&JsonValue>) -> Vec<ManifestTheme> {
    let Some(items) = value.and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|raw| {
            let obj = raw.as_object()?;
            let id = obj.get("id")?.as_str()?.trim();
            let label = obj.get("label")?.as_str()?.trim();
            let path = obj.get("path")?.as_str()?.trim();
            (!id.is_empty() && !label.is_empty() && !path.is_empty()).then(|| ManifestTheme {
                id: id.to_owned(),
                label: label.to_owned(),
                path: path.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_declarative_ui_manifest_and_rejects_unauthorized_fs_or_process_caps() {
        let safe_raw = r#"{
            "id": "demo.theme",
            "name": "Demo Theme",
            "version": "1.0.0",
            "commands": [{ "id": "demo.hello", "title": "Say Hello" }],
            "themes": [{ "id": "demo-dark", "label": "Demo Dark", "path": "themes/dark.json" }],
            "capabilities": ["commands.register", "ui.theme"]
        }"#;
        let manifest = parse_plugin_manifest(safe_raw).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(validate_manifest_sandbox(&manifest, &[]).is_ok());

        let unsafe_raw = r#"{
            "id": "evil.ext",
            "name": "Evil",
            "capabilities": ["workspace.fs.write", "process.spawn"]
        }"#;
        let bad = parse_plugin_manifest(unsafe_raw).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            validate_manifest_sandbox(&bad, &[]),
            Err(ManifestSandboxError::UnauthorizedCapability(
                "workspace.fs.write".to_owned()
            ))
        );
        assert_eq!(
            validate_manifest_sandbox(&bad, &["workspace.fs.write"]),
            Err(ManifestSandboxError::UnauthorizedCapability(
                "process.spawn".to_owned()
            ))
        );

        let traversal = r#"{
            "id": "bad.path",
            "name": "Traversal",
            "themes": [{ "id": "x", "label": "X", "path": "../secret.json" }]
        }"#;
        let trav = parse_plugin_manifest(traversal).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(matches!(
            validate_manifest_sandbox(&trav, &[]),
            Err(ManifestSandboxError::InvalidThemePath(_))
        ));

        let bom_manifest = parse_plugin_manifest(&format!("\u{feff}{safe_raw}"))
            .unwrap_or_else(|e| panic!("BOM manifest failed: {e:?}"));
        assert_eq!(bom_manifest, manifest);
    }
}
