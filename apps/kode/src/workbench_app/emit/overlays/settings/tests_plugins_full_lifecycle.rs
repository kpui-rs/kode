// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end temp-dir integration test loading both a user-dir TOML plugin and a workspace
//! `.kode/plugins/` JSON plugin exercising all 8 extension points, duplicate-ID diagnostics,
//! clean disable with zero leftovers, and re-enable restoration.

use std::fs;
use std::path::Path;

use kode_core::plugins::{PluginConfigState, PluginLifecycleStatus};
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::super::dropdown::SettingsDropdownId;
use super::super::schema::SettingsPageId;
use super::{TempDir, open_plugins_page};
use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
use crate::workbench_app::emit::statusbar::actions::StatusbarMsg;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenMode};
use crate::workbench_app::services::plugin_service::PluginService;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::shell_state::plugins_config::{
    PluginSettingValue, PluginSettingsConfig, PluginSettingsValues,
};

const USER_ID: &str = "alpha-toml";
const WS_ID: &str = "beta-json";

fn write_dual_plugins(user_plugins: &Path, ws_plugins: &Path) {
    write_alpha_toml_plugin(user_plugins);
    write_beta_json_plugin(ws_plugins);
}

fn write_alpha_toml_plugin(user_plugins: &Path) {
    let alpha = user_plugins.join(USER_ID);
    fs::create_dir_all(alpha.join("themes")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        alpha.join("themes").join("alpha.jsonc"),
        "{ \"name\": \"Alpha Dawn\", \"dark\": true, \"colors\": { \"accent\": \"#22C55E\" } }\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        alpha.join("plugin.toml"),
        r#"schema_version = 1
id = "alpha-toml"
name = "Alpha TOML"
version = "1.0.0"
capabilities = ["ui.contribution", "commands.register", "themes.register", "language.provider", "lsp.register", "formatter.register", "settings.section"]
[[commands]]
id = "alpha.unique"
title = "Alpha: Unique Run"
[[commands]]
id = "shared.ping"
title = "Alpha: Shared Ping"
[[panels]]
id = "shared.panel"
title = "Alpha Panel"
[[status_bar]]
id = "alpha.status"
text = "ALPHA:OK"
command = "alpha.unique"
[[context_menus]]
id = "alpha.ctx"
menu = "editor"
command_id = "alpha.unique"
title = "Alpha Context"
[[languages]]
id = "alpha-lang"
display_name = "Alpha Lang"
extensions = ["alx"]
[[lsp_servers]]
server_name = "alpha-ls"
display_label = "Alpha LS"
languages = ["alpha-lang"]
executables = ["alpha-ls"]
[[formatters]]
formatter_id = "alpha-fmt"
display_label = "Alpha Fmt"
languages = ["alpha-lang"]
executable = "alpha-fmt"
[[themes]]
id = "shared-theme"
label = "Alpha Dawn"
path = "themes/alpha.jsonc"
[[contributes.settings]]
key = "enabled_flag"
title = "Alpha Flag"
type = "boolean"
default = false
"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
}

fn write_beta_json_plugin(ws_plugins: &Path) {
    let beta = ws_plugins.join(WS_ID);
    fs::create_dir_all(beta.join("themes")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        beta.join("themes").join("beta.jsonc"),
        "{ \"name\": \"Beta Dusk\", \"dark\": false, \"colors\": { \"accent\": \"#3B82F6\", \"foreground\": \"#ZZZZZZ\" } }\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        beta.join("kode-plugin.json"),
        r#"{
  "schema_version": 1,
  "id": "beta-json",
  "name": "Beta JSON",
  "version": "2.0.0",
  "capabilities": ["ui.contribution", "commands.register", "themes.register", "language.provider", "lsp.register", "formatter.register", "settings.section"],
  "contributes": {
    "commands": [
      { "id": "beta.unique", "title": "Beta: Unique Run" },
      { "id": "shared.ping", "title": "Beta: Shared Ping" }
    ],
    "panels": [
      { "id": "shared.panel", "title": "Beta Panel" }
    ],
    "status_bar": [
      { "id": "beta.status", "text": "BETA:OK", "command": "beta.unique", "priority": 10 }
    ],
    "context_menus": [
      { "id": "beta.ctx", "menu": "editor", "command_id": "beta.unique", "title": "Beta Context", "order": 1 }
    ],
    "languages": [
      { "id": "beta-lang", "display_name": "Beta Lang", "extensions": ["btx"] }
    ],
    "lsp_servers": [
      { "server_name": "beta-ls", "display_label": "Beta LS", "languages": ["beta-lang"], "executables": ["beta-ls"] }
    ],
    "formatters": [
      { "formatter_id": "beta-fmt", "display_label": "Beta Fmt", "languages": ["beta-lang"], "executable": "beta-fmt" }
    ],
    "themes": [
      { "id": "shared-theme", "label": "Beta Dusk", "path": "themes/beta.jsonc" }
    ],
    "settings": [
      { "key": "mode", "title": "Beta Mode", "type": "enum", "options": ["fast", "strict"], "default": "fast" }
    ]
  }
}"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
}

fn palette_command_titles(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
) -> Vec<String> {
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    state
        .0
        .shell
        .w6
        .quick_open
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            QuickOpenItemKind::PluginCommand { title, .. } => Some(title.clone()),
            _ => None,
        })
        .collect()
}

fn open_command_palette(session: &mut crate::fixture::WorkbenchSession<HeadlessHost>) {
    let commands_idx = QuickOpenMode::ALL
        .iter()
        .position(|m| *m == QuickOpenMode::Commands)
        .unwrap_or(2) as u64;
    session
        .dispatch_message(WorkbenchMsg::OpenQuickOpen(commands_idx))
        .unwrap_or_else(|e| panic!("open palette: {e}"));
}

fn toggle_plugin(session: &mut crate::fixture::WorkbenchSession<HeadlessHost>, idx: usize) {
    let already_open = session
        .runtime
        .state()
        .is_ok_and(|s| s.0.shell.settings_open);
    if !already_open {
        open_plugins_page(session);
    } else {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(
                actions::SELECT_PAGE | SettingsPageId::Plugins as u64,
            ))
            .unwrap_or_else(|e| panic!("select plugins page: {e}"));
    }
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + idx as u64,
        ))
        .unwrap_or_else(|e| panic!("toggle plugin {idx}: {e}"));
}

#[test]
#[allow(clippy::too_many_lines, reason = "Covers full dual-plugin lifecycle across all 8 contribution points")]
fn dual_user_toml_and_workspace_json_full_lifecycle_conflicts_and_zero_leftovers() {
    let root = TempDir::new("dual-full");
    let user_plugins = root.0.join("user-plugins");
    let ws_plugins = root.0.join(".kode").join("plugins");
    write_dual_plugins(&user_plugins, &ws_plugins);
    let settings_path = root.0.join("settings.jsonc");
    fs::write(&settings_path, "{\n  \"plugins.autoActivate\": true\n}\n")
        .unwrap_or_else(|e| panic!("{e}"));

    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::load_from_startup_path(&settings_path),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &root.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));

    let (alpha_idx, beta_idx) = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut c = state.0.controller.borrow_mut();
        c.plugin_service = PluginService::with_dirs(
            Some(user_plugins),
            Some(ws_plugins),
            &PluginConfigState::default(),
            false,
        );
        let snap = c.plugin_snapshot();
        let a = snap
            .descriptors
            .iter()
            .position(|d| d.manifest.id.as_str() == USER_ID)
            .unwrap_or_else(|| panic!("alpha-toml missing"));
        let b = snap
            .descriptors
            .iter()
            .position(|d| d.manifest.id.as_str() == WS_ID)
            .unwrap_or_else(|| panic!("beta-json missing"));
        // Workspace plugin awaits consent; user plugin with privileged caps awaits consent too.
        assert_eq!(snap.descriptors[a].status, PluginLifecycleStatus::AwaitingConsent);
        assert_eq!(snap.descriptors[b].status, PluginLifecycleStatus::AwaitingConsent);
        (a, b)
    };

    // Enable both plugins so all 8 extension points are live and conflicts are detected.
    toggle_plugin(&mut session, alpha_idx);
    toggle_plugin(&mut session, beta_idx);

    // 1. Duplicate-ID diagnostics + deterministic workspace precedence across command/panel/theme.
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert_eq!(snap.contributions.commands.len(), 3);
        assert_eq!(snap.contributions.panels.len(), 1);
        assert_eq!(snap.contributions.panels[0].title, "Beta Panel");
        assert_eq!(snap.contributions.status_bar_items.len(), 2);
        assert_eq!(snap.contributions.context_menu_items.len(), 2);
        assert_eq!(snap.contributions.languages.len(), 2);
        assert_eq!(snap.dynamic_tools().lsp_servers.len(), 2);
        assert_eq!(snap.dynamic_tools().formatters.len(), 2);
        assert_eq!(snap.plugin_themes().len(), 1);
        assert_eq!(snap.plugin_themes()[0].name, "Beta Dusk");
        assert_eq!(snap.contributions.settings_sections.len(), 2);

        let conflicts: Vec<&String> = snap
            .diagnostics
            .iter()
            .filter(|d| d.contains("contribution conflict"))
            .collect();
        assert_eq!(conflicts.len(), 3, "expected 3 conflict warnings: {:?}", snap.diagnostics);
        assert!(snap.descriptors[alpha_idx].diagnostics.iter().any(|d| d.contains("shared.ping")));
        assert!(snap.descriptors[alpha_idx].diagnostics.iter().any(|d| d.contains("shared.panel")));
        assert!(snap.descriptors[alpha_idx].diagnostics.iter().any(|d| d.contains("shared-theme")));
    }

    // 2. Command Palette shows deduplicated commands (workspace wins shared.ping).
    open_command_palette(&mut session);
    let titles = palette_command_titles(&session);
    assert!(titles.contains(&"Alpha: Unique Run".to_owned()));
    assert!(titles.contains(&"Beta: Unique Run".to_owned()));
    assert!(titles.contains(&"Beta: Shared Ping".to_owned()));
    assert!(!titles.contains(&"Alpha: Shared Ping".to_owned()));

    // 3. Status bar click executes beta.unique and records MRU.
    session
        .dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::PluginItem(0)))
        .unwrap_or_else(|e| panic!("status bar click: {e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            state.0.shell.notice.as_deref(),
            Some("[beta-json] Beta: Unique Run")
        );
    }

    // 4. Context menu invocation dispatches active plugin item.
    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::PluginItem(0).encode(),
        ))
        .unwrap_or_else(|e| panic!("ctx menu click: {e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.0.shell.notice.as_deref(), Some("[beta-json] Beta Context"));
    }

    // 5. Reopen Settings after Quick Open closed it, select workspace plugin theme, and persist a plugin setting on disk.
    open_plugins_page(&mut session);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::AppearanceGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::TOGGLE_DROPDOWN | SettingsDropdownId::Theme as u64,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_THEME_BASE))
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            state.0.shell.settings.v5.selected_theme_id,
            "plugin:beta-json:shared-theme"
        );
    }
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::Plugins as u64,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_SELECT_BASE + alpha_idx as u64,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TAB_SETTINGS))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_SETTING_EDIT_BASE))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
        .unwrap_or_else(|e| panic!("{e}"));
    let saved = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    let vals = PluginSettingsValues::hydrate_from_jsonc(&saved);
    let alpha_field = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        super::super::pages_plugins::settings_tab::flatten_plugin_fields(
            &c.plugin_snapshot().descriptors[alpha_idx],
        )[0]
        .clone()
    };
    assert_eq!(vals.resolve(USER_ID, &alpha_field), PluginSettingValue::Bool(true));

    // 6. Disable workspace JSON -> promotes shadowed user TOML and clears conflict warnings.
    toggle_plugin(&mut session, beta_idx);
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert!(
            !snap.diagnostics.iter().any(|d| d.contains("contribution conflict")),
            "stale conflict warning lingered: {:?}",
            snap.diagnostics
        );
        assert!(
            !snap.descriptors[alpha_idx]
                .diagnostics
                .iter()
                .any(|d| d.contains("contribution conflict")),
            "stale conflict diagnostic lingered on alpha: {:?}",
            snap.descriptors[alpha_idx].diagnostics
        );
        assert_eq!(snap.contributions.panels[0].title, "Alpha Panel");
        assert_eq!(snap.plugin_themes()[0].name, "Alpha Dawn");
        assert_eq!(snap.dynamic_tools().lsp_servers.len(), 1);
        assert_eq!(snap.dynamic_tools().formatters.len(), 1);
    }
    open_command_palette(&mut session);
    let after_ws_off = palette_command_titles(&session);
    assert!(after_ws_off.contains(&"Alpha: Shared Ping".to_owned()));
    assert!(!after_ws_off.contains(&"Beta: Unique Run".to_owned()));

    // 7. Disable user TOML too -> ZERO leftovers across all 8 contribution points and diagnostics.
    toggle_plugin(&mut session, alpha_idx);
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert!(snap.contributions.commands.is_empty());
        assert!(snap.contributions.panels.is_empty());
        assert!(snap.contributions.status_bar_items.is_empty());
        assert!(snap.contributions.context_menu_items.is_empty());
        assert!(snap.contributions.languages.is_empty());
        assert!(snap.contributions.lsp_servers.is_empty());
        assert!(snap.contributions.formatters.is_empty());
        assert!(snap.contributions.themes.is_empty());
        assert!(snap.contributions.settings_sections.is_empty());
        assert!(snap.plugin_themes().is_empty());
        assert!(snap.dynamic_tools().lsp_servers.is_empty());
        assert!(snap.dynamic_tools().formatters.is_empty());
        assert!(snap.diagnostics.is_empty(), "stale diagnostics lingered: {:?}", snap.diagnostics);
        assert!(!super::super::pages_plugins::settings_tab::has_plugin_settings(&snap.descriptors[alpha_idx]));
        assert!(!super::super::pages_plugins::settings_tab::has_plugin_settings(&snap.descriptors[beta_idx]));
    }
    open_command_palette(&mut session);
    assert!(palette_command_titles(&session).is_empty());
    let disk_off = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    let cfg_off = PluginSettingsConfig::hydrate_from_jsonc(&disk_off);
    assert!(cfg_off.disabled.contains(USER_ID));
    assert!(cfg_off.disabled.contains(WS_ID));

    // 8. Re-enable both -> full restoration with deterministic conflict warning and no duplicates.
    toggle_plugin(&mut session, alpha_idx);
    toggle_plugin(&mut session, beta_idx);
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert_eq!(snap.contributions.commands.len(), 3);
        assert_eq!(snap.contributions.panels.len(), 1);
        assert_eq!(snap.contributions.status_bar_items.len(), 2);
        assert_eq!(snap.contributions.context_menu_items.len(), 2);
        assert_eq!(snap.contributions.languages.len(), 2);
        assert_eq!(snap.dynamic_tools().lsp_servers.len(), 2);
        assert_eq!(snap.dynamic_tools().formatters.len(), 2);
        assert_eq!(snap.plugin_themes().len(), 1);
        assert_eq!(snap.contributions.settings_sections.len(), 2);
        assert_eq!(
            snap.diagnostics.iter().filter(|d| d.contains("contribution conflict")).count(),
            3
        );
    }
}
