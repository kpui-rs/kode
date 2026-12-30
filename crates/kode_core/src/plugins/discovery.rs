// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic built-in module seeding and confined filesystem plugin discovery.

use std::fs;
use std::path::{Path, PathBuf};

use super::manifest::parse_plugin_manifest_file;
use super::types::{
    PLUGIN_SCHEMA_VERSION, PluginCapability, PluginDescriptor, PluginId, PluginLifecycleStatus,
    PluginManifest, PluginManifestError, PluginSource, validate_safe_relative_path,
};

/// Maximum subdirectories scanned inside one plugin root to bound startup I/O.
pub const MAX_PLUGIN_DIRS_PER_ROOT: usize = 256;

/// Ordered manifest filenames recognized inside a plugin folder.
pub const PLUGIN_MANIFEST_CANDIDATES: &[&str] = &["plugin.toml", "plugin.json", "kode-plugin.json"];

const BUILTIN_MODULES: &[(&str, &str, &str, &[PluginCapability])] = &[
    (
        "kode.explorer",
        "File Explorer",
        "Workspace file tree, filtering, file operations, and Git status badges.",
        &[PluginCapability::UiContribution, PluginCapability::ReadWorkspace],
    ),
    (
        "kode.git",
        "Git Integration",
        "Status staging, commit composer, branch management, and repository log.",
        &[
            PluginCapability::UiContribution,
            PluginCapability::CommandsRegister,
            PluginCapability::ReadWorkspace,
        ],
    ),
    (
        "kode.search",
        "Global Search & Replace",
        "Streaming workspace search with glob filters and regex capture-group replace.",
        &[
            PluginCapability::UiContribution,
            PluginCapability::CommandsRegister,
            PluginCapability::ReadWorkspace,
        ],
    ),
    (
        "kode.terminal",
        "Integrated Terminal",
        "Multi-tab split terminal sessions with search highlights and shell profiles.",
        &[PluginCapability::UiContribution, PluginCapability::CommandsRegister],
    ),
    (
        "kode.lsp",
        "Language Servers (LSP)",
        "Built-in multi-language LSP catalog, probing, diagnostics, and navigation.",
        &[
            PluginCapability::LanguageProvider,
            PluginCapability::LspRegister,
            PluginCapability::SettingsSection,
        ],
    ),
    (
        "kode.formatters",
        "Code Formatting",
        "External formatter routing and format-on-save pipeline.",
        &[
            PluginCapability::FormatterRegister,
            PluginCapability::CommandsRegister,
            PluginCapability::SettingsSection,
        ],
    ),
    (
        "kode.themes",
        "Color Themes",
        "Built-in dark, light, and high-contrast workbench color theme families.",
        &[PluginCapability::ThemesRegister, PluginCapability::SettingsSection],
    ),
];

/// Returns descriptors for the workbench's bundled core modules.
#[must_use]
pub fn builtin_plugin_descriptors() -> Vec<PluginDescriptor> {
    BUILTIN_MODULES
        .iter()
        .filter_map(|(id, name, desc, caps)| {
            let parsed_id = PluginId::parse(id).ok()?;
            Some(PluginDescriptor {
                manifest: PluginManifest {
                    schema_version: PLUGIN_SCHEMA_VERSION,
                    id: parsed_id,
                    name: (*name).to_owned(),
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    description: (*desc).to_owned(),
                    author: "kongweiguang".to_owned(),
                    capabilities: caps.to_vec(),
                    contributions: Vec::new(),
                },
                source: PluginSource::Builtin,
                manifest_path: None,
                root_dir: None,
                enabled: true,
                status: PluginLifecycleStatus::Builtin,
                diagnostics: Vec::new(),
            })
        })
        .collect()
}

/// Discovers candidate plugin descriptors from optional user and workspace plugin directories.
///
/// When `safe_mode` is `true`, all external directories are skipped without touching disk.
#[must_use]
pub fn discover_external_plugins(
    user_plugins_dir: Option<&Path>,
    workspace_plugins_dir: Option<&Path>,
    safe_mode: bool,
) -> (Vec<PluginDescriptor>, Vec<String>) {
    if safe_mode {
        return (Vec::new(), Vec::new());
    }
    let mut found = Vec::new();
    let mut diagnostics = Vec::new();
    if let Some(user_dir) = user_plugins_dir {
        scan_root(user_dir, false, &mut found, &mut diagnostics);
    }
    if let Some(ws_dir) = workspace_plugins_dir {
        scan_root(ws_dir, true, &mut found, &mut diagnostics);
    }
    (found, diagnostics)
}

/// Verifies that a manifest-relative resource resolves strictly inside `plugin_root`.
pub fn resolve_confined_plugin_path(
    plugin_root: &Path,
    relative: &str,
) -> Result<PathBuf, PluginManifestError> {
    validate_safe_relative_path(relative)?;
    let canonical_root = plugin_root
        .canonicalize()
        .map_err(|err| PluginManifestError::Io(err.to_string()))?;
    let candidate = plugin_root.join(relative);
    let canonical_target = candidate
        .canonicalize()
        .map_err(|err| PluginManifestError::Io(err.to_string()))?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(PluginManifestError::InvalidPath(format!(
            "path escapes plugin root: {relative}"
        )));
    }
    Ok(canonical_target)
}

fn scan_root(
    root: &Path,
    is_workspace: bool,
    out: &mut Vec<PluginDescriptor>,
    diagnostics: &mut Vec<String>,
) {
    if !root.is_dir() {
        return;
    }
    let Ok(canonical_root) = root.canonicalize() else {
        return;
    };
    let Ok(read_dir) = fs::read_dir(root) else {
        diagnostics.push(format!(
            "failed to read plugin directory `{}`",
            root.display()
        ));
        return;
    };
    let mut subdirs: Vec<PathBuf> = read_dir
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    subdirs.sort();
    subdirs.truncate(MAX_PLUGIN_DIRS_PER_ROOT);

    for dir in subdirs {
        if let Some(desc) = load_plugin_dir(&dir, &canonical_root, is_workspace, diagnostics) {
            out.push(desc);
        }
    }
}

fn load_plugin_dir(
    dir: &Path,
    canonical_root: &Path,
    is_workspace: bool,
    diagnostics: &mut Vec<String>,
) -> Option<PluginDescriptor> {
    let Ok(canonical_dir) = dir.canonicalize() else {
        diagnostics.push(format!("skipped unreadable plugin folder `{}`", dir.display()));
        return None;
    };
    if !canonical_dir.starts_with(canonical_root) {
        diagnostics.push(format!(
            "rejected symlink escape outside plugin root: `{}`",
            dir.display()
        ));
        return None;
    }
    let manifest_path = PLUGIN_MANIFEST_CANDIDATES
        .iter()
        .map(|name| canonical_dir.join(name))
        .find(|path| path.is_file())?;
    let source = if is_workspace {
        PluginSource::WorkspaceDir(canonical_dir.clone())
    } else {
        PluginSource::UserDir(canonical_dir.clone())
    };
    match parse_plugin_manifest_file(&manifest_path) {
        Ok(manifest) => Some(PluginDescriptor {
            manifest,
            source,
            manifest_path: Some(manifest_path),
            root_dir: Some(canonical_dir),
            enabled: false,
            status: PluginLifecycleStatus::Disabled,
            diagnostics: Vec::new(),
        }),
        Err(err) => {
            let fallback_id = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("invalid-plugin")
                .to_ascii_lowercase();
            let msg = format!("manifest error in `{}`: {err}", manifest_path.display());
            diagnostics.push(msg.clone());
            let id = PluginId::parse(&fallback_id)
                .or_else(|_| PluginId::parse("invalid.plugin"))
                .ok()?;
            Some(PluginDescriptor {
                manifest: PluginManifest {
                    schema_version: PLUGIN_SCHEMA_VERSION,
                    id,
                    name: fallback_id,
                    version: "0.0.0".to_owned(),
                    description: msg.clone(),
                    author: String::new(),
                    capabilities: Vec::new(),
                    contributions: Vec::new(),
                },
                source,
                manifest_path: Some(manifest_path),
                root_dir: Some(canonical_dir),
                enabled: false,
                status: PluginLifecycleStatus::Error(msg.clone()),
                diagnostics: vec![msg],
            })
        }
    }
}
