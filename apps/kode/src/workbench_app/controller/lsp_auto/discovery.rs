// @author kongweiguang
#![deny(unsafe_code)]

//! Language server discovery, JSONC settings parsing, and monorepo root-marker resolution.

use std::path::{Path, PathBuf};

use kode_core::workbench::{JsonValue, JsoncParser, workspace_settings_path};
use kode_lsp::{
    DiscoverySource, DynamicLspServerSpec, LspServerConfig, builtin_server_configs,
    discover_lsp_servers_in_path_with_pathext,
};

/// Resolves the highest-precedence server for one language: user, project, plugins, then built-ins.
#[cfg(test)]
pub(super) fn resolve_language_server(
    root: &Path,
    language: &str,
    user_source: &str,
) -> Option<kode_lsp::DiscoveredServer> {
    resolve_language_server_with_plugins(root, language, user_source, &[])
}

/// Resolves the highest-precedence server for one language including enabled plugin contributions.
pub(super) fn resolve_language_server_with_plugins(
    root: &Path,
    language: &str,
    user_source: &str,
    dynamic_servers: &[DynamicLspServerSpec],
) -> Option<kode_lsp::DiscoveredServer> {
    let path_var = std::env::var_os("PATH");
    let pathext_var = std::env::var_os("PATHEXT");
    resolve_language_server_with_plugins_in_path(
        root,
        language,
        user_source,
        dynamic_servers,
        path_var.as_deref(),
        pathext_var.as_deref(),
    )
}

/// Resolves a server against explicit `PATH`/`PATHEXT` so plugin tests avoid mutating process env.
pub(super) fn resolve_language_server_with_plugins_in_path(
    root: &Path,
    language: &str,
    user_source: &str,
    dynamic_servers: &[DynamicLspServerSpec],
    path_var: Option<&std::ffi::OsStr>,
    pathext_var: Option<&std::ffi::OsStr>,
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
    // Enabled plugin LSP specs sit between explicit user/project overrides and built-ins.
    for spec in dynamic_servers {
        if claimed.contains(&spec.server_name) {
            continue;
        }
        for executable in &spec.executables {
            let trimmed = executable.trim();
            if trimmed.is_empty() || trimmed.contains('\0') {
                continue;
            }
            configured.push(
                LspServerConfig::new(&spec.server_name, trimmed)
                    .with_args(spec.args.clone())
                    .with_languages(spec.languages.clone()),
            );
        }
    }
    for builtin in builtin_server_configs() {
        if !claimed.contains(&builtin.server_name) {
            configured.push(builtin);
        }
    }
    discover_lsp_servers_in_path_with_pathext(path_var, pathext_var, &configured)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_lsp_server_resolves_and_stops_when_disabled() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-w30-lsp-{}-{nanos}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let bin_name = if cfg!(windows) { "acme-ls.cmd" } else { "acme-ls" };
        let bin_path = dir.join(bin_name);
        std::fs::write(&bin_path, "echo acme\n").unwrap_or_else(|e| panic!("write bin: {e}"));
        let pathext = cfg!(windows).then_some(std::ffi::OsStr::new(".EXE;.CMD;.BAT"));
        let dynamic = [DynamicLspServerSpec {
            plugin_id: "acme-suite".to_owned(),
            server_name: "acme-ls".to_owned(),
            display_label: "Acme LS".to_owned(),
            languages: vec!["acme".to_owned()],
            executables: vec!["acme-ls".to_owned()],
            args: vec!["--stdio".to_owned()],
            install_hint: "install acme-ls".to_owned(),
            config_section: None,
        }];

        let found = resolve_language_server_with_plugins_in_path(
            &dir,
            "acme",
            "{}",
            &dynamic,
            Some(dir.as_os_str()),
            pathext,
        );
        assert!(found.is_some(), "expected enabled plugin LSP server to resolve");
        let server = found.unwrap();
        assert_eq!(server.server_name, "acme-ls");
        assert_eq!(server.args, vec!["--stdio"]);

        // Disabling removes the dynamic entry so lookup stops resolving immediately.
        let disabled = resolve_language_server_with_plugins_in_path(
            &dir,
            "acme",
            "{}",
            &[],
            Some(dir.as_os_str()),
            pathext,
        );
        assert!(disabled.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
