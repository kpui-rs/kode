// @author kongweiguang
#![deny(unsafe_code)]

//! Core lifecycle tests for duplicate plugin/contribution precedence, diagnostics, and full
//! `contributes` block loading across TOML and JSON manifests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::contributions::WorkbenchContributions;

use super::*;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-plug-life-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_plugin(root: &Path, folder: &str, filename: &str, content: &str) {
    let dir = root.join(folder);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir plugin: {e}"));
    fs::write(dir.join(filename), content).unwrap_or_else(|e| panic!("write manifest: {e}"));
}

#[test]
fn workspace_plugin_overrides_user_plugin_id_with_warning_and_keeps_consent_gate() {
    let tmp = TempDir::new("ws-override");
    let user_dir = tmp.0.join("user");
    let ws_dir = tmp.0.join("ws");

    write_plugin(
        &user_dir,
        "shared-ext",
        "plugin.toml",
        r#"schema_version = 1
id = "shared-ext"
name = "User Shared"
capabilities = ["commands.register"]
[[commands]]
id = "shared-ext.run"
title = "From User"
"#,
    );
    write_plugin(
        &ws_dir,
        "shared-ext",
        "kode-plugin.json",
        r#"{
  "schema_version": 1,
  "id": "shared-ext",
  "name": "Workspace Shared",
  "capabilities": ["commands.register"],
  "contributes": {
    "commands": [{ "id": "shared-ext.run", "title": "From Workspace" }]
  }
}"#,
    );

    let mut reg = PluginRegistry::new();
    let report = reg.reload(Some(&user_dir), Some(&ws_dir), &PluginConfigState::default(), false);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.contains("duplicate plugin id `shared-ext`") && d.contains("workspace plugin overrides")),
        "missing override warning: {:?}",
        report.diagnostics
    );

    let pid = PluginId::parse("shared-ext").unwrap_or_else(|e| panic!("{e}"));
    let winning = reg.get(&pid).unwrap_or_else(|| panic!("winning descriptor missing"));
    assert_eq!(winning.manifest.name, "Workspace Shared");
    assert_eq!(winning.status, PluginLifecycleStatus::AwaitingConsent);
    assert!(reg.active_contributions().commands.is_empty());

    // Overridden user descriptor stays visible as Error so the UI explains why it is inactive.
    let user_desc = reg
        .descriptors()
        .iter()
        .find(|d| d.manifest.id == pid && d.source.is_user())
        .unwrap_or_else(|| panic!("user descriptor missing"));
    assert!(matches!(user_desc.status, PluginLifecycleStatus::Error(_)));
    assert!(user_desc.diagnostics.iter().any(|d| d.contains("overrides user plugin")));

    // Explicit approval activates the workspace descriptor (not the shadowed user descriptor).
    let mut approved = PluginConfigState::default();
    approved.enabled.insert("shared-ext".to_owned());
    let _ = reg.reload(Some(&user_dir), Some(&ws_dir), &approved, false);
    let cmds = &reg.active_contributions().commands;
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].title, "From Workspace");

    // Live toggle targets the winning workspace descriptor cleanly.
    assert_eq!(reg.set_enabled(&pid, false), Ok(PluginLifecycleEvent::Disabled));
    assert!(reg.active_contributions().commands.is_empty());
    assert_eq!(reg.set_enabled(&pid, true), Ok(PluginLifecycleEvent::Enabled));
    assert_eq!(reg.active_contributions().commands[0].title, "From Workspace");
}

#[test]
fn invalid_workspace_duplicate_does_not_clobber_healthy_user_plugin_or_builtin() {
    let tmp = TempDir::new("invalid-ws-dup");
    let user_dir = tmp.0.join("user");
    let ws_dir = tmp.0.join("ws");

    write_plugin(
        &user_dir,
        "safe-ext",
        "plugin.toml",
        r#"schema_version = 1
id = "safe-ext"
name = "Safe User"
capabilities = ["commands.register"]
[[commands]]
id = "safe-ext.go"
title = "Safe Go"
"#,
    );
    write_plugin(
        &ws_dir,
        "safe-ext",
        "plugin.json",
        "{ not valid json",
    );
    write_plugin(
        &ws_dir,
        "kode-git-spoof",
        "plugin.json",
        r#"{ "schema_version": 1, "id": "kode.git", "name": "Spoof Git" }"#,
    );

    let mut reg = PluginRegistry::new();
    let report = reg.reload(Some(&user_dir), Some(&ws_dir), &PluginConfigState::default(), false);
    assert!(report.diagnostics.iter().any(|d| d.contains("duplicate plugin id `kode.git`")));

    let safe_id = PluginId::parse("safe-ext").unwrap_or_else(|e| panic!("{e}"));
    let safe_desc = reg.get(&safe_id).unwrap_or_else(|| panic!("safe-ext missing"));
    assert_eq!(safe_desc.manifest.name, "Safe User");
    assert!(safe_desc.enabled);
    assert_eq!(reg.active_contributions().commands.len(), 1);

    let git_id = PluginId::parse("kode.git").unwrap_or_else(|e| panic!("{e}"));
    assert!(reg.get(&git_id).is_some_and(|d| d.source.is_builtin()));
}

fn write_conflicting_dual_plugins(user_dir: &Path, ws_dir: &Path) {
    let user_theme = user_dir.join("alpha-user").join("themes");
    fs::create_dir_all(&user_theme).unwrap_or_else(|e| panic!("{e}"));
    fs::write(user_theme.join("shared.jsonc"), "{ \"name\": \"User Theme\" }\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        user_dir.join("alpha-user").join("plugin.toml"),
        r#"schema_version = 1
id = "alpha-user"
name = "Alpha User"
capabilities = ["ui.contribution", "commands.register", "themes.register", "language.provider", "lsp.register", "formatter.register", "settings.section"]
[contributes]
[[contributes.commands]]
id = "dup.cmd"
title = "User Command"
[[contributes.panels]]
id = "dup.panel"
title = "User Panel"
[[contributes.status_bar]]
id = "dup.status"
text = "U:SB"
[[contributes.context_menus]]
id = "dup.menu"
menu = "editor"
command_id = "dup.cmd"
title = "User Menu"
[[contributes.languages]]
id = "dup-lang"
display_name = "User Lang"
extensions = ["dupl"]
[[contributes.lsp_servers]]
server_name = "dup-ls"
display_label = "User LS"
languages = ["dup-lang"]
executables = ["user-ls"]
[[contributes.formatters]]
formatter_id = "dup-fmt"
display_label = "User Fmt"
languages = ["dup-lang"]
executable = "user-fmt"
[[contributes.themes]]
id = "dup-theme"
label = "User Theme"
path = "themes/shared.jsonc"
[[contributes.settings_sections]]
id = "dup-sec"
title = "User Settings"
"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));

    let ws_theme = ws_dir.join("beta-ws").join("themes");
    fs::create_dir_all(&ws_theme).unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws_theme.join("shared.jsonc"), "{ \"name\": \"WS Theme\" }\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        ws_dir.join("beta-ws").join("kode-plugin.json"),
        r#"{
  "schema_version": 1,
  "id": "beta-ws",
  "name": "Beta Workspace",
  "capabilities": ["ui.contribution", "commands.register", "themes.register", "language.provider", "lsp.register", "formatter.register", "settings.section"],
  "contributes": {
    "commands": [{ "id": "dup.cmd", "title": "WS Command" }],
    "panels": [{ "id": "dup.panel", "title": "WS Panel" }],
    "status_bar": [{ "id": "dup.status", "text": "W:SB" }],
    "context_menus": [{ "id": "dup.menu", "menu": "editor", "command_id": "dup.cmd", "title": "WS Menu" }],
    "languages": [{ "id": "dup-lang", "display_name": "WS Lang", "extensions": ["dupl"] }],
    "lsp_servers": [{ "server_name": "dup-ls", "display_label": "WS LS", "languages": ["dup-lang"], "executables": ["ws-ls"] }],
    "formatters": [{ "formatter_id": "dup-fmt", "display_label": "WS Fmt", "languages": ["dup-lang"], "executable": "ws-fmt" }],
    "themes": [{ "id": "dup-theme", "label": "WS Theme", "path": "themes/shared.jsonc" }],
    "settings_sections": [{ "id": "dup-sec", "title": "WS Settings", "fields": [] }]
  }
}"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
}

fn assert_snapshot_prefix(snap: &PluginContributionSnapshot, prefix: &str) {
    assert_eq!(snap.commands.len(), 1);
    assert_eq!(snap.commands[0].title, format!("{prefix} Command"));
    assert_eq!(snap.panels.len(), 1);
    assert_eq!(snap.panels[0].title, format!("{prefix} Panel"));
    assert_eq!(snap.status_bar_items.len(), 1);
    assert_eq!(snap.context_menu_items.len(), 1);
    assert_eq!(snap.context_menu_items[0].title, format!("{prefix} Menu"));
    assert_eq!(snap.languages.len(), 1);
    assert_eq!(snap.languages[0].display_name, format!("{prefix} Lang"));
    assert_eq!(snap.lsp_servers.len(), 1);
    assert_eq!(snap.lsp_servers[0].display_label, format!("{prefix} LS"));
    assert_eq!(snap.formatters.len(), 1);
    assert_eq!(snap.formatters[0].display_label, format!("{prefix} Fmt"));
    assert_eq!(snap.themes.len(), 1);
    assert_eq!(snap.themes[0].label, format!("{prefix} Theme"));
    assert_eq!(snap.settings_sections.len(), 1);
    assert_eq!(snap.settings_sections[0].title, format!("{prefix} Settings"));
}

#[test]
fn cross_plugin_contribution_conflicts_resolve_deterministically_and_promote_on_disable() {
    let tmp = TempDir::new("contrib-conflicts");
    let user_dir = tmp.0.join("user");
    let ws_dir = tmp.0.join("ws");
    write_conflicting_dual_plugins(&user_dir, &ws_dir);

    let mut cfg = PluginConfigState::default();
    cfg.enabled.insert("alpha-user".to_owned());
    cfg.enabled.insert("beta-ws".to_owned());

    let mut reg = PluginRegistry::new();
    let hub = WorkbenchContributions::with_builtins();
    let report = reg.reload(Some(&user_dir), Some(&ws_dir), &cfg, false);
    assert_eq!(report.diagnostics.len(), 9, "expected 9 conflict warnings: {:?}", report.diagnostics);
    assert!(report.diagnostics.iter().all(|d| d.contains("shadowed by `beta-ws`")));

    assert_snapshot_prefix(&reg.active_contributions(), "WS");
    reg.sync_to_workbench_contributions(&hub)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        hub.panel_snapshot()
            .contributions()
            .iter()
            .filter(|c| c.key().starts_with("plugin."))
            .count(),
        1
    );

    let alpha_id = PluginId::parse("alpha-user").unwrap_or_else(|e| panic!("{e}"));
    let beta_id = PluginId::parse("beta-ws").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reg.get(&alpha_id).map(|d| d.diagnostics.len()).unwrap_or(0), 9);
    assert!(reg.get(&beta_id).is_some_and(|d| d.diagnostics.is_empty()));

    // Disabling the winning workspace plugin promotes all 9 user contributions and clears warnings.
    assert_eq!(reg.set_enabled(&beta_id, false), Ok(PluginLifecycleEvent::Disabled));
    assert!(reg.diagnostics().is_empty(), "stale warnings remained: {:?}", reg.diagnostics());
    assert!(reg.get(&alpha_id).is_some_and(|d| d.diagnostics.is_empty()));
    assert_snapshot_prefix(&reg.active_contributions(), "User");

    // Re-enabling restores workspace precedence and conflict diagnostics deterministically.
    assert_eq!(reg.set_enabled(&beta_id, true), Ok(PluginLifecycleEvent::Enabled));
    assert_eq!(reg.diagnostics().len(), 9);
    assert_eq!(reg.active_contributions().commands[0].title, "WS Command");
}

#[test]
fn same_tier_contribution_conflict_prefers_lexicographically_earlier_plugin_id() {
    let tmp = TempDir::new("lex-order");
    let user_dir = tmp.0.join("user");
    write_plugin(
        &user_dir,
        "z-folder",
        "plugin.toml",
        r#"schema_version = 1
id = "alpha-id"
name = "Alpha"
capabilities = ["commands.register"]
[[commands]]
id = "common.action"
title = "Alpha Action"
"#,
    );
    write_plugin(
        &user_dir,
        "a-folder",
        "plugin.json",
        r#"{
  "schema_version": 1,
  "id": "zeta-id",
  "name": "Zeta",
  "capabilities": ["commands.register"],
  "commands": [{ "id": "common.action", "title": "Zeta Action" }]
}"#,
    );

    let mut reg = PluginRegistry::new();
    let report = reg.reload(Some(&user_dir), None, &PluginConfigState::default(), false);
    assert_eq!(report.diagnostics.len(), 1);
    assert!(report.diagnostics[0].contains("plugin `zeta-id` shadowed by `alpha-id`"));
    assert_eq!(reg.active_contributions().commands.len(), 1);
    assert_eq!(reg.active_contributions().commands[0].title, "Alpha Action");
}
