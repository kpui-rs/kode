// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests covering manifest parsing, confinement, capability policy, and atomic reload.

use std::fs;
use std::path::PathBuf;

use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-plugins-{tag}-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[derive(Default)]
struct RecordingProxy {
    commands: Vec<String>,
    panels: Vec<String>,
    status_items: Vec<String>,
    menus: Vec<String>,
    themes: Vec<String>,
    lsps: Vec<String>,
    formatters: Vec<String>,
    settings: Vec<String>,
}

impl CommandProxy for RecordingProxy {
    fn clear_commands(&mut self) { self.commands.clear(); }
    fn register_command(&mut self, c: &ActivePluginCommand) { self.commands.push(c.title.clone()); }
}
impl PanelProxy for RecordingProxy {
    fn clear_panels(&mut self) { self.panels.clear(); }
    fn register_panel(&mut self, p: &ActivePluginPanel) { self.panels.push(p.title.clone()); }
}
impl StatusBarProxy for RecordingProxy {
    fn clear_status_bar_items(&mut self) { self.status_items.clear(); }
    fn register_status_bar_item(&mut self, s: &ActivePluginStatusBarItem) {
        self.status_items.push(s.text.clone());
    }
}
impl ContextMenuProxy for RecordingProxy {
    fn clear_context_menu_items(&mut self) { self.menus.clear(); }
    fn register_context_menu_item(&mut self, m: &ActivePluginContextMenuItem) {
        self.menus.push(m.title.clone());
    }
}
impl ThemeProxy for RecordingProxy {
    fn clear_themes(&mut self) { self.themes.clear(); }
    fn register_theme(&mut self, t: &ActivePluginTheme) { self.themes.push(t.label.clone()); }
}
impl LanguageServerProxy for RecordingProxy {
    fn clear_lsp_servers(&mut self) { self.lsps.clear(); }
    fn register_lsp_server(&mut self, s: &ActivePluginLspServer) {
        self.lsps.push(s.server_name.clone());
    }
}
impl FormatterProxy for RecordingProxy {
    fn clear_formatters(&mut self) { self.formatters.clear(); }
    fn register_formatter(&mut self, f: &ActivePluginFormatter) {
        self.formatters.push(f.formatter_id.clone());
    }
}
impl SettingsProxy for RecordingProxy {
    fn clear_settings_sections(&mut self) { self.settings.clear(); }
    fn register_settings_section(&mut self, s: &ActivePluginSettingsSection) {
        self.settings.push(s.title.clone());
    }
}

#[test]
fn plugin_id_rejects_traversal_uppercase_and_control_chars() {
    assert!(PluginId::parse("hello-ext").is_ok());
    assert!(PluginId::parse("vendor.lang_v1").is_ok());
    for bad in ["", " ", "../escape", "a/b", "a\\b", "Upper", ".leading", "trailing.", "a..b", "a\0b"] {
        assert!(PluginId::parse(bad).is_err(), "expected `{bad}` to be rejected");
    }
}

#[test]
fn parses_plugin_toml_with_bom_comments_arrays_and_all_contributions() {
    let raw = "\u{feff}# plugin manifest\n\
schema_version = 1\n\
id = \"hello-ext\"\n\
name = \"Hello Extension\"\n\
version = \"0.1.0\"\n\
description = \"Sample declarative plugin\"\n\
author = \"kongweiguang\"\n\
capabilities = [\n\
  \"ui.contribution\",\n\
  \"commands.register\",\n\
  \"themes.register\",\n\
]\n\
\n\
[[commands]]\n\
id = \"hello-ext.ping\"\n\
title = \"Hello Extension: Ping\" # trailing comment\n\
\n\
[[status_bar_items]]\n\
id = \"hello-ext.status\"\n\
text = \"EXT:OK\"\n\
tooltip = \"Hello Extension status\"\n\
priority = 10\n\
\n\
[[context_menu_items]]\n\
id = \"hello-ext.ctx\"\n\
menu = \"editor\"\n\
command_id = \"hello-ext.ping\"\n\
title = \"Ping from Context\"\n\
\n\
[[themes]]\n\
id = \"hello-dark\"\n\
label = \"Hello Dark\"\n\
path = \"themes/dark.json\"\n";

    let manifest = parse_plugin_toml(raw).unwrap_or_else(|e| panic!("parse failed: {e}"));
    assert_eq!(manifest.id.as_str(), "hello-ext");
    assert_eq!(manifest.name, "Hello Extension");
    assert_eq!(manifest.capabilities.len(), 3);
    assert_eq!(manifest.contributions.len(), 4);
}

#[test]
fn parses_plugin_jsonc_and_rejects_traversal_and_duplicates() {
    let json = "\u{feff}{\n\
        // comment allowed\n\
        \"schema_version\": 1,\n\
        \"id\": \"json-ext\",\n\
        \"name\": \"JSON Ext\",\n\
        \"capabilities\": [\"commands.register\"],\n\
        \"commands\": [{ \"id\": \"json.run\", \"title\": \"JSON Run\" }]\n\
    }";
    let parsed = parse_plugin_jsonc(json).unwrap_or_else(|e| panic!("json failed: {e}"));
    assert_eq!(parsed.id.as_str(), "json-ext");

    let traversal = r#"{
        "schema_version": 1,
        "id": "bad-path",
        "name": "Bad",
        "themes": [{ "id": "t1", "label": "T1", "path": "../secret.json" }]
    }"#;
    assert!(matches!(
        parse_plugin_jsonc(traversal),
        Err(PluginManifestError::InvalidPath(_))
    ));

    let abs_path = r#"{
        "schema_version": 1,
        "id": "abs-path",
        "name": "Abs",
        "themes": [{ "id": "t1", "label": "T1", "path": "C:\\secret.json" }]
    }"#;
    assert!(matches!(
        parse_plugin_jsonc(abs_path),
        Err(PluginManifestError::InvalidPath(_))
    ));

    let dup_contrib = r#"{
        "schema_version": 1,
        "id": "dup-c",
        "name": "Dup",
        "commands": [
            { "id": "cmd.a", "title": "One" },
            { "id": "cmd.a", "title": "Two" }
        ]
    }"#;
    assert!(matches!(
        parse_plugin_jsonc(dup_contrib),
        Err(PluginManifestError::DuplicateContribution(_))
    ));
}

#[test]
fn deny_by_default_policy_blocks_privileged_capabilities() {
    let deny = PluginCapabilityPolicy::deny_all();
    assert!(deny.check_all(&[PluginCapability::CommandsRegister]).is_err());

    let safe = PluginCapabilityPolicy::declarative_defaults();
    assert!(safe.check_all(&[PluginCapability::UiContribution, PluginCapability::CommandsRegister]).is_ok());
    assert!(safe.check_all(&[PluginCapability::ProcessExec]).is_err());
    assert!(safe.check_all(&[PluginCapability::NetworkFetch]).is_err());
    assert!(safe.check_all(&[PluginCapability::WriteWorkspace]).is_err());
    assert!(
        safe.to_grant_capabilities()
            .contains(&crate::services::GrantCapability::CommandsRegister)
    );
}

#[test]
fn registry_discovers_user_plugin_rejects_duplicates_and_toggles_proxy_live() {
    let root = temp_dir("registry");
    let user_dir = root.join("user-plugins");
    let p1 = user_dir.join("hello-ext");
    let p2 = user_dir.join("hello-dup");
    fs::create_dir_all(&p1).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(&p2).unwrap_or_else(|e| panic!("{e}"));
    let toml_body = "schema_version = 1\nid = \"hello-ext\"\nname = \"Hello Extension\"\ncapabilities = [\"ui.contribution\", \"commands.register\"]\n[[commands]]\nid = \"hello-ext.ping\"\ntitle = \"Hello Extension: Ping\"\n[[status_bar_items]]\nid = \"hello-ext.status\"\ntext = \"EXT:OK\"\n";
    fs::write(p1.join("plugin.toml"), toml_body).unwrap_or_else(|e| panic!("{e}"));
    fs::write(p2.join("plugin.toml"), toml_body).unwrap_or_else(|e| panic!("{e}"));

    let mut reg = PluginRegistry::new();
    let cfg = PluginConfigState::default();
    let report = reg.reload(Some(&user_dir), None, &cfg, false);
    assert!(report.committed);
    assert!(
        report.diagnostics.iter().any(|d| d.contains("duplicate plugin id")),
        "expected duplicate diagnostic, got {:?}",
        report.diagnostics
    );

    let mut proxy = RecordingProxy::default();
    reg.sync_to_proxy(&mut proxy);
    assert_eq!(proxy.commands, vec!["Hello Extension: Ping"]);
    assert_eq!(proxy.status_items, vec!["EXT:OK"]);

    let pid = PluginId::parse("hello-ext").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reg.set_enabled(&pid, false), Ok(PluginLifecycleEvent::Disabled));
    reg.sync_to_proxy(&mut proxy);
    assert!(proxy.commands.is_empty());
    assert!(proxy.status_items.is_empty());

    assert_eq!(reg.set_enabled(&pid, true), Ok(PluginLifecycleEvent::Enabled));
    reg.sync_to_proxy(&mut proxy);
    assert_eq!(proxy.commands, vec!["Hello Extension: Ping"]);

    // Safe mode skips external plugins completely.
    let safe_report = reg.reload(Some(&user_dir), None, &cfg, true);
    assert_eq!(safe_report.total_plugins, builtin_plugin_descriptors().len());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parses_settings_sections_and_contributes_settings_with_scalar_defaults() {
    let toml_manifest = r#"
schema_version = 1
id = "prefs-demo"
name = "Prefs Demo"
capabilities = ["settings.section", "ui.contribution"]

[[status_bar]]
id = "prefs.badge"
text = "PREFS"
tooltip = "Open prefs"
alignment = "left"
priority = 5
command = "prefs.open"

[[contributes.settings]]
key = "auto_lint"
title = "Auto Lint"
description = "Run lint automatically on save."
type = "boolean"
default = true

[[contributes.settings]]
key = "endpoint"
title = "API Endpoint"
type = "string"
default = "https://example.invalid"

[[contributes.settings]]
key = "mode"
title = "Mode"
type = "enum"
options = ["fast", "balanced", "strict"]
default = "balanced"

[[contributes.settings]]
key = "retries"
title = "Max Retries"
type = "integer"
default = 3
"#;
    let parsed = parse_plugin_toml(toml_manifest).unwrap_or_else(|e| panic!("parse failed: {e}"));
    let sb = parsed.contributions.iter().find_map(|c| match c {
        PluginContribution::StatusBarItem {
            id, alignment, priority, command_id, ..
        } => Some((id, alignment, priority, command_id)),
        _ => None,
    });
    assert_eq!(
        sb.map(|(id, a, p, cmd)| (id.as_str(), *a, *p, cmd.as_deref())),
        Some(("prefs.badge", crate::contributions::StatusbarAlignment::Left, 5, Some("prefs.open")))
    );

    let fields = parsed.contributions.iter().find_map(|c| match c {
        PluginContribution::SettingsSection { fields, .. } => Some(fields),
        _ => None,
    });
    let fields = fields.unwrap_or_else(|| panic!("settings section missing"));
    assert_eq!(fields.len(), 4);
    assert_eq!(fields[0].kind, PluginSettingFieldKind::Bool);
    assert_eq!(fields[0].default_value, "true");
    assert_eq!(fields[1].kind, PluginSettingFieldKind::String);
    assert_eq!(fields[1].default_value, "https://example.invalid");
    assert_eq!(
        fields[2].kind,
        PluginSettingFieldKind::Choice(vec!["fast".into(), "balanced".into(), "strict".into()])
    );
    assert_eq!(fields[2].default_value, "balanced");
    assert_eq!(fields[3].kind, PluginSettingFieldKind::Int);
    assert_eq!(fields[3].default_value, "3");
}

#[test]
fn rejects_duplicate_plugin_setting_keys_within_section() {
    let dup_key_toml = r#"
schema_version = 1
id = "dup-prefs"
name = "Dup Prefs"
[[settings_sections]]
id = "general"
title = "General"
fields = []
[[contributes.settings]]
key = "flag"
title = "One"
type = "boolean"
[[contributes.settings]]
key = "flag"
title = "Two"
type = "boolean"
"#;
    assert!(matches!(
        parse_plugin_toml(dup_key_toml),
        Err(PluginManifestError::DuplicateContribution(_))
    ));
}

#[test]
fn disabling_last_plugin_removes_status_bar_item_from_workbench_contributions() {
    let root = temp_dir("sb-cleanup");
    let user_dir = root.join("user-plugins");
    let p1 = user_dir.join("sb-ext");
    fs::create_dir_all(&p1).unwrap_or_else(|e| panic!("{e}"));
    let toml_body = "schema_version = 1\nid = \"sb-ext\"\nname = \"SB Ext\"\ncapabilities = [\"ui.contribution\"]\n[[status_bar_items]]\nid = \"sb-ext.item\"\ntext = \"SB:LIVE\"\n";
    fs::write(p1.join("plugin.toml"), toml_body).unwrap_or_else(|e| panic!("{e}"));

    let mut reg = PluginRegistry::new();
    let hub = crate::contributions::WorkbenchContributions::with_builtins();
    let cfg = PluginConfigState::default();
    let _ = reg.reload(Some(&user_dir), None, &cfg, false);
    reg.sync_to_workbench_contributions(&hub)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        hub.statusbar_snapshot()
            .contributions()
            .iter()
            .any(|c| c.key() == "plugin.sb-ext.status.sb-ext.item")
    );

    let pid = PluginId::parse("sb-ext").unwrap_or_else(|e| panic!("{e}"));
    let _ = reg.set_enabled(&pid, false);
    reg.sync_to_workbench_contributions(&hub)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        !hub.statusbar_snapshot()
            .contributions()
            .iter()
            .any(|c| c.key().starts_with("plugin."))
    );

    let _ = fs::remove_dir_all(&root);
}
