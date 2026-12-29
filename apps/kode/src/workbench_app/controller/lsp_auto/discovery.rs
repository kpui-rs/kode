// @author kongweiguang
#![deny(unsafe_code)]

//! Language server discovery, JSONC settings parsing, and monorepo root-marker resolution.

use std::path::{Path, PathBuf};

use kode_core::workbench::{JsonValue, JsoncParser, workspace_settings_path};
use kode_lsp::{
    DiscoverySource, LspServerConfig, builtin_server_configs, discover_lsp_servers,
};

/// Resolves the highest-precedence server for one language: user, project, then PATH discovery.
pub(super) fn resolve_language_server(
    root: &Path,
    language: &str,
    user_source: &str,
) -> Option<kode_lsp::DiscoveredServer> {
    let mut claimed: Vec<String> = Vec::new();
    let mut configured: Vec<LspServerConfig> = Vec::new();
    if let Some((servers, names)) = parse_server_settings(user_source, root) {
        configured.extend(servers);
        claimed.extend(names);
    }
    let workspace_file = workspace_settings_path(root);
    if let Some(source) = std::fs::metadata(&workspace_file)
        .ok()
        .filter(|metadata| metadata.is_file() && metadata.len() <= 2 * 1024 * 1024)
        .and_then(|_| std::fs::read_to_string(&workspace_file).ok())
        && let Some((servers, names)) = parse_server_settings(&source, root)
    {
        for server in servers {
            if !claimed.contains(&server.server_name) {
                claimed.push(server.server_name.clone());
                configured.push(server);
            }
        }
        for name in names {
            if !claimed.contains(&name) {
                claimed.push(name);
            }
        }
    }
    for builtin in builtin_server_configs() {
        if !claimed.contains(&builtin.server_name) {
            configured.push(builtin);
        }
    }
    discover_lsp_servers(&configured)
        .into_iter()
        .find(|server| {
            (!claimed.contains(&server.server_name)
                || server.source == DiscoverySource::ConfigOverride)
                && (server.languages.is_empty()
                    || server
                        .languages
                        .iter()
                        .any(|item| item.eq_ignore_ascii_case(language)))
        })
}

/// Walks up from `active_doc_path` (or `workspace_root`) looking for any project root marker.
#[must_use]
pub(super) fn resolve_project_root(
    workspace_root: &Path,
    active_doc_path: Option<&Path>,
    root_markers: &[String],
) -> PathBuf {
    let start = active_doc_path.and_then(Path::parent).unwrap_or(workspace_root);
    if !root_markers.is_empty() {
        for dir in start.ancestors() {
            if root_markers.iter().any(|marker| dir.join(marker).exists()) {
                return dir.to_path_buf();
            }
        }
    }
    workspace_root.to_path_buf()
}

/// Parses bounded JSONC server entries without joining command arguments into a shell string.
pub(super) fn parse_server_settings(
    source: &str,
    root: &Path,
) -> Option<(Vec<LspServerConfig>, Vec<String>)> {
    let document = JsoncParser.parse(source).ok()?;
    let servers = document
        .get("lsp.servers")
        .or_else(|| document.get("lsp")?.get("servers"))?
        .as_array()?;
    let mut out = Vec::new();
    let mut claimed = Vec::new();
    for entry in servers.iter().take(64) {
        let executable = entry
            .get("executable")
            .or_else(|| entry.get("command"))
            .and_then(JsonValue::as_str);
        let name = entry
            .get("name")
            .or_else(|| entry.get("id"))
            .and_then(JsonValue::as_str)
            .or(executable);
        let Some(name) = name.filter(|name| !name.trim().is_empty()) else {
            continue;
        };
        claimed.push(name.to_owned());
        if entry
            .get("autoStart")
            .is_some_and(|value| value.as_bool() != Some(true))
        {
            continue;
        }
        let Some(executable) = executable else {
            continue;
        };
        if executable.trim().is_empty() || executable.contains('\0') {
            continue;
        }
        let (Some(args), Some(languages)) = (
            string_array(entry.get("args")),
            string_array(entry.get("languages")),
        ) else {
            continue;
        };
        let Some(root_markers) = string_array(
            entry
                .get("rootMarkers")
                .or_else(|| entry.get("root_markers")),
        ) else {
            continue;
        };
        let path = Path::new(executable);
        let program = if !path.is_absolute() && executable.contains(['/', '\\']) {
            root.join(path).to_string_lossy().into_owned()
        } else {
            executable.to_owned()
        };
        out.push(
            LspServerConfig::new(name, program)
                .with_args(args)
                .with_languages(languages)
                .with_root_markers(root_markers),
        );
    }
    Some((out, claimed))
}

/// Rejects malformed vectors and embedded NULs instead of silently changing arguments.
fn string_array(value: Option<&JsonValue>) -> Option<Vec<String>> {
    let Some(value) = value else {
        return Some(Vec::new());
    };
    let items = value.as_array()?;
    if items.len() > 128 {
        return None;
    }
    items
        .iter()
        .map(|item| {
            item.as_str()
                .filter(|text| !text.contains('\0'))
                .map(str::to_owned)
        })
        .collect()
}
