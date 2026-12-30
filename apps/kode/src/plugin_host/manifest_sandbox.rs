// @author kongweiguang
#![deny(unsafe_code)]

//! Declarative plugin manifest parser and capability allowlist sandbox (zero `serde_json`).
//!
//! Permits UI-only declarative contributions (`commands`, `themes`) while strictly rejecting
//! unauthorized filesystem, process, or network capabilities before any extension activates.

use std::collections::BTreeSet;

use kode_core::services::GrantCapability;
use kode_core::workbench::jsonc::{JsonValue, JsoncParser};

const ALLOWED_DECLARATIVE_CAPS: [&str; 5] = [
    "commands.register",
    "themes.register",
    "ui.theme",
    "ui.panel",
    "ui.statusbar",
];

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

/// Sandboxed extension registration containing only validated declarative contributions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredExtension {
    pub id: String,
    pub commands: Vec<ManifestCommand>,
    pub themes: Vec<ManifestTheme>,
    allowed_capabilities: BTreeSet<String>,
}

impl RegisteredExtension {
    /// Checks whether a runtime capability request is allowed by this extension's sandbox.
    pub fn check_runtime_capability(&self, requested: &str) -> Result<(), ManifestSandboxError> {
        if self.allowed_capabilities.contains(requested) {
            Ok(())
        } else {
            Err(ManifestSandboxError::UnauthorizedCapability(
                requested.to_owned(),
            ))
        }
    }
}

/// Error returned when a manifest is malformed or requests an unauthorized capability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestSandboxError {
    InvalidJsonc(String),
    MissingField(&'static str),
    InvalidIdentifier(String),
    DuplicateContribution(String),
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

/// Enforces the explicit capability allowlist, safe identifiers, and relative theme paths.
pub fn validate_manifest_sandbox(
    manifest: &PluginManifest,
    granted_capabilities: &[&str],
) -> Result<(), ManifestSandboxError> {
    validate_safe_id(&manifest.id)?;
    let mut seen_cmds = BTreeSet::new();
    for cmd in &manifest.commands {
        validate_safe_id(&cmd.id)?;
        if !seen_cmds.insert(cmd.id.as_str()) {
            return Err(ManifestSandboxError::DuplicateContribution(cmd.id.clone()));
        }
    }
    let mut seen_themes = BTreeSet::new();
    for theme in &manifest.themes {
        validate_safe_id(&theme.id)?;
        if !seen_themes.insert(theme.id.as_str()) {
            return Err(ManifestSandboxError::DuplicateContribution(theme.id.clone()));
        }
        if theme.path.contains("..")
            || theme.path.starts_with('/')
            || theme.path.starts_with('\\')
            || theme.path.contains(':')
        {
            return Err(ManifestSandboxError::InvalidThemePath(theme.path.clone()));
        }
    }
    for cap in &manifest.capabilities {
        let is_declarative = ALLOWED_DECLARATIVE_CAPS.contains(&cap.as_str());
        let is_granted = granted_capabilities.contains(&cap.as_str());
        if !is_declarative && !is_granted {
            return Err(ManifestSandboxError::UnauthorizedCapability(cap.clone()));
        }
    }
    Ok(())
}

/// Validates and registers a declarative extension manifest via `kode_core::plugins`.
pub fn register_declarative_manifest(
    manifest: &PluginManifest,
    granted_capabilities: &[&str],
) -> Result<RegisteredExtension, ManifestSandboxError> {
    validate_manifest_sandbox(manifest, granted_capabilities)?;
    let _ = kode_core::plugins::PluginId::parse(&manifest.id)
        .map_err(|err| ManifestSandboxError::InvalidIdentifier(err.to_string()))?;
    let allowed_capabilities = manifest
        .capabilities
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    Ok(RegisteredExtension {
        id: manifest.id.clone(),
        commands: manifest.commands.clone(),
        themes: manifest.themes.clone(),
        allowed_capabilities,
    })
}

/// Maps manifest capability strings onto frozen host [`GrantCapability`] checks.
#[must_use]
pub fn map_manifest_capability(capability: &str) -> Option<GrantCapability> {
    match capability {
        "workspace.fs.read" => Some(GrantCapability::WorkspaceFsRead),
        "workspace.fs.write" => Some(GrantCapability::WorkspaceFsWrite),
        "network.http" | "net.http" => Some(GrantCapability::NetworkHttp),
        "process.spawn" | "shell.exec" => Some(GrantCapability::ProcessSpawn),
        "commands.register" => Some(GrantCapability::CommandsRegister),
        "ui.panel" => Some(GrantCapability::UiPanel),
        "ui.statusbar" => Some(GrantCapability::UiStatusbar),
        _ => None,
    }
}

fn validate_safe_id(id: &str) -> Result<(), ManifestSandboxError> {
    if id.is_empty()
        || id.chars().any(|ch| {
            ch.is_control()
                || ch.is_whitespace()
                || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
    {
        return Err(ManifestSandboxError::InvalidIdentifier(id.to_owned()));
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

    #[test]
    fn closes_ui_prefix_bypass_and_rejects_duplicate_ids() {
        let spoofed = parse_plugin_manifest(
            r#"{ "id": "spoof.ext", "name": "Spoof", "capabilities": ["ui.fs.write"] }"#,
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            register_declarative_manifest(&spoofed, &[]),
            Err(ManifestSandboxError::UnauthorizedCapability(
                "ui.fs.write".to_owned()
            ))
        );

        let dup = parse_plugin_manifest(
            r#"{
                "id": "dup.ext",
                "name": "Dup",
                "commands": [
                    { "id": "cmd.a", "title": "First" },
                    { "id": "cmd.a", "title": "Second" }
                ]
            }"#,
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            register_declarative_manifest(&dup, &[]),
            Err(ManifestSandboxError::DuplicateContribution(
                "cmd.a".to_owned()
            ))
        );

        let safe = parse_plugin_manifest(
            r#"{
                "id": "ui.ext",
                "name": "UI Only",
                "commands": [{ "id": "ui.ext.open", "title": "Open" }],
                "themes": [{ "id": "ui-dark", "label": "UI Dark", "path": "themes/ui.json" }],
                "capabilities": ["commands.register", "themes.register"]
            }"#,
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        let registered =
            register_declarative_manifest(&safe, &[]).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(registered.check_runtime_capability("commands.register").is_ok());
        assert!(registered.check_runtime_capability("network.http").is_err());
    }

    #[test]
    fn plugin_host_denies_ungranted_fs_and_network_capabilities_with_audit() {
        use std::sync::Arc;
        use kode_core::WorkspaceId;
        use kode_core::services::{
            AuditOutcome, ExtensionGrantIdentity, ExtensionId, GrantBoundary, GrantError,
        };
        use super::super::error::PluginHostError;
        use super::super::rpc::{PluginRpcRequest, PluginRpcResponse};
        use super::super::transport::{CancellationToken, PluginRpcTransport};
        use super::super::PluginHost;

        #[derive(Debug)]
        struct NoopTransport;
        impl PluginRpcTransport for NoopTransport {
            fn exchange(
                &self,
                _req: &PluginRpcRequest,
                _cancel: &CancellationToken,
            ) -> Result<PluginRpcResponse, PluginHostError> {
                Err(PluginHostError::TransportClosed)
            }
            fn cancel(&self, _id: kode_core::services::RequestId) {}
        }

        let host = PluginHost::new(
            ExtensionGrantIdentity {
                extension_id: ExtensionId::new(99),
                install_id: 1,
                artifact_id: "sha256:sandbox-test".to_owned(),
                workspace_id: Some(WorkspaceId::new(7)),
            },
            [GrantCapability::CommandsRegister],
            Arc::new(NoopTransport),
        );
        for cap_name in ["workspace.fs.write", "network.http"] {
            let cap = map_manifest_capability(cap_name).unwrap_or_else(|| panic!("{cap_name}"));
            assert_eq!(
                host.check_capability(cap, GrantBoundary::Execution),
                Err(PluginHostError::Grant(GrantError::Denied))
            );
        }
        assert!(
            host.audit_records()
                .iter()
                .any(|e| e.outcome() == AuditOutcome::Rejected)
        );
    }
}
