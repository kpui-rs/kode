// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end tests for plugin commands, status bar, editor context menu, confined themes,
//! dynamic LSP/formatter registration, disable/reload cleanup, and Appearance dropdown wiring.

use std::fs;
use std::path::Path;

use kode_core::plugins::{PluginConfigState, PluginLifecycleStatus};
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::super::dropdown::SettingsDropdownId;
use super::super::schema::SettingsPageId;
use super::{TempDir, committed_slot_text, has_slot, open_plugins_page};
use crate::theme::theme_catalog::PluginThemeSource;
use crate::theme::{KodeThemeId, MAX_THEME_BYTES, ThemeCatalogSnapshot};
use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenMode};
use crate::workbench_app::services::plugin_service::PluginService;
use crate::workbench_app::shell_state::{ActiveInput, SettingsState};
use crate::workbench_app::shell_state::plugins_config::PluginSettingsConfig;
use crate::workbench_app::theme::UiTheme;

const ACME_PLUGIN_ID: &str = "acme-suite";
const ACME_THEME_ID: &str = "plugin:acme-suite:ocean-slate";

fn write_acme_suite_plugin(user_plugins: &Path) {
    let dir = user_plugins.join(ACME_PLUGIN_ID);
    let themes_dir = dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap_or_else(|e| panic!("mkdir acme-suite: {e}"));
    let theme_base = "{\n  \"colors\": { \"frame\": \"#F2F4F8\", \"card\": \"#FFFFFF\" }\n}\n";
    fs::write(themes_dir.join("base.jsonc"), theme_base)
        .unwrap_or_else(|e| panic!("write base theme: {e}"));
    let theme_main = "{\n  // Confined relative include inside plugin root.\n  \"include\": \"base.jsonc\",\n  \"name\": \"Ocean Slate\",\n  \"dark\": false,\n  \"colors\": { \"chrome\": \"#FAFBFC\" }\n}\n";
    fs::write(themes_dir.join("ocean-slate.jsonc"), theme_main)
        .unwrap_or_else(|e| panic!("write ocean-slate theme: {e}"));
    let toml = r#"schema_version = 1
id = "acme-suite"
name = "Acme Suite"
version = "0.2.0"
description = "Full ecosystem verification plugin"
author = "kongweiguang"
capabilities = ["ui.contribution", "commands.register", "themes.register", "formatter.register", "lsp.register"]

[[commands]]
id = "acme-suite.ping"
title = "Acme Suite: Ping"
category = "Acme"

[[status_bar_items]]
id = "acme-suite.status"
text = "ACME:ON"
tooltip = "Acme Suite active"
command_id = "acme-suite.ping"

[[context_menu_items]]
id = "acme-suite.ctx.ping"
menu = "editor"
command_id = "acme-suite.ping"
title = "Acme: Ping"
group = "extensions"
order = 10

[[themes]]
id = "ocean-slate"
label = "Ocean Slate"
path = "themes/ocean-slate.jsonc"

[[formatters]]
formatter_id = "acme-fmt"
display_label = "Acme Format"
languages = ["acme"]
executable = "acme-fmt"
args = ["--stdin"]
stdin_mode = "assume_filename"

[[lsp_servers]]
server_name = "acme-ls"
display_label = "Acme Language Server"
languages = ["acme"]
executables = ["acme-ls"]
install_hint = "install acme-ls"
"#;
    fs::write(dir.join("plugin.toml"), toml).unwrap_or_else(|e| panic!("write plugin.toml: {e}"));
}

fn make_session(
    tag: &str,
) -> (
    TempDir,
    std::path::PathBuf,
    crate::fixture::WorkbenchSession<HeadlessHost>,
    usize,
) {
    let root = TempDir::new(tag);
    let user_plugins = root.0.join("user-plugins");
    write_acme_suite_plugin(&user_plugins);
    let settings_path = root.0.join("settings.jsonc");
    fs::write(&settings_path, "{\n  \"plugins.autoActivate\": true\n}\n")
        .unwrap_or_else(|e| panic!("write settings: {e}"));
    let session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::load_from_startup_path(&settings_path),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &root.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    let idx = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut controller = state.0.controller.borrow_mut();
        controller.plugin_service = PluginService::with_dirs(
            Some(user_plugins),
            None,
            &PluginConfigState::default(),
            false,
        );
        controller
            .plugin_snapshot()
            .descriptors
            .iter()
            .position(|d| d.manifest.id.as_str() == ACME_PLUGIN_ID)
            .unwrap_or_else(|| panic!("acme-suite not discovered"))
    };
    (root, settings_path, session, idx)
}

fn has_acme_command(session: &crate::fixture::WorkbenchSession<HeadlessHost>) -> bool {
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    state.0.shell.w6.quick_open.items.iter().any(|item| matches!(
        &item.kind,
        QuickOpenItemKind::PluginCommand { title, .. } if title == "Acme Suite: Ping"
    ))
}

fn editor_menu_key() -> NodeKey {
    NodeKey::from_str("kode/editor_menu/menu")
}

fn editor_menu_snapshot(
    controller: std::rc::Rc<std::cell::RefCell<crate::workbench_app::controller::KodeWorkbench>>,
) -> (bool, bool, Option<String>) {
    use kpui::prelude::{AppRuntime, AppSetup, Application, ScopeId, SlotWriter, ValueState};
    use crate::workbench_app::{WorkbenchApp, messages::{WorkbenchRoutes, WorkbenchState}};

    struct MenuProbe {
        inner: WorkbenchApp,
    }
    impl Application for MenuProbe {
        type State = ValueState<WorkbenchState>;
        type Message = WorkbenchMsg;
        type Routes = WorkbenchRoutes;
        fn initial_state(&self) -> Self::State {
            let mut st = <WorkbenchApp as Application>::initial_state(&self.inner);
            st.0.shell.w6.editor_context_menu = Some((120.0, 140.0));
            st
        }
        fn register(
            &mut self,
            setup: &mut AppSetup<'_, Self::State, Self::Message>,
        ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
            <WorkbenchApp as Application>::register(&mut self.inner, setup)
        }
        fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) {
            <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
        }
        fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
            <WorkbenchApp as Application>::reducer()
        }
    }

    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(controller, &kode_core::WorkbenchSettings::new()).with_regions(
        std::rc::Rc::clone(&scopes_cell),
        std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
    );
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut rt = AppRuntime::new(MenuProbe { inner }, host).unwrap_or_else(|e| panic!("probe rt: {e}"));
    let scope = rt.create_scope().unwrap_or_else(|e| panic!("probe scope: {e}"));
    rt.bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope)
        .unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: dummy, topbar: dummy, left: dummy, editor: dummy,
        bottom: dummy, right: dummy, status: dummy, overlay: scope,
    }));
    rt.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("probe frame: {e}"));
    let menu = editor_menu_key();
    let kernel = rt.kernel();
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    let has_sep = slots.iter().any(|s| s.key == menu.child(199));
    let has_item = slots.iter().any(|s| s.key == menu.child(200));
    let label = slots
        .iter()
        .find(|s| s.key == menu.child(200).child(2))
        .and_then(|s| kernel.committed_text(scope, s).map(str::to_owned));
    (has_sep, has_item, label)
}

fn assert_acme_dynamic_tools_enabled(
    c: &crate::workbench_app::controller::KodeWorkbench,
) {
    let snap = c.plugin_snapshot();
    assert!(snap.contributions.status_bar_items.iter().any(|s| s.text == "ACME:ON"));
    assert!(snap.find_plugin_theme(ACME_THEME_ID).is_some());
    let fmt = snap
        .dynamic_tools()
        .formatter_for_language("ACME", None)
        .unwrap_or_else(|| panic!("formatter missing"));
    assert_eq!(
        fmt.build_args("demo.acme"),
        vec!["--stdin".to_owned(), "--assume-filename=demo.acme".to_owned()]
    );
    let resolved_fmt =
        crate::workbench_app::services::format_service::resolve_formatter_command_with_plugins(
            "{}",
            "demo.acme",
            Some(snap.dynamic_tools()),
        );
    assert_eq!(
        resolved_fmt,
        Some((
            "acme-fmt".to_owned(),
            vec!["--stdin".to_owned(), "--assume-filename=demo.acme".to_owned()],
        ))
    );
    let probed_lsp = crate::workbench_app::services::lsp_manager::probe_dynamic_servers(
        snap.dynamic_tools(),
        None,
        None,
        true,
        &[],
        &std::collections::BTreeSet::new(),
    );
    assert_eq!(probed_lsp.len(), 1);
    assert_eq!(probed_lsp[0].0.server_name, "acme-ls");
    assert_eq!(c.plugin_service.dynamic_tools().lsp_servers.len(), 1);
    assert_eq!(c.plugin_service.proxy().themes.len(), 1);
}

fn assert_acme_enabled_live(session: &mut crate::fixture::WorkbenchSession<HeadlessHost>) {
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_acme_dynamic_tools_enabled(&state.0.controller.borrow());
    }

    let commands_idx = QuickOpenMode::ALL
        .iter()
        .position(|m| *m == QuickOpenMode::Commands)
        .unwrap_or(2) as u64;
    session
        .dispatch_message(WorkbenchMsg::OpenQuickOpen(commands_idx))
        .unwrap_or_else(|e| panic!("open palette: {e}"));
    assert!(has_acme_command(session));

    let (has_sep, has_item, item_label) =
        editor_menu_snapshot(std::rc::Rc::clone(&session.controller));
    assert!(has_sep, "plugin menu separator missing");
    assert!(has_item, "plugin menu row missing");
    assert_eq!(item_label.as_deref(), Some("Acme: Ping"));
    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::PluginItem(0).encode(),
        ))
        .unwrap_or_else(|e| panic!("click plugin menu item: {e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.0.shell.notice.as_deref(), Some("[acme-suite] Acme: Ping"));
        assert!(state.0.shell.w6.editor_context_menu.is_none());
        assert_eq!(state.0.shell.active_input, ActiveInput::Editor);
    }

    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::AppearanceGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("select appearance: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::TOGGLE_DROPDOWN | SettingsDropdownId::Theme as u64,
        ))
        .unwrap_or_else(|e| panic!("open theme dropdown: {e}"));
    let dropdown = NodeKey::from_str("kode/settings/dropdown_menu");
    assert!(has_slot(session, dropdown.child(7)), "plugin theme row 7 missing");
    assert_eq!(
        committed_slot_text(session, dropdown.child(7).child(2)).as_deref(),
        Some("Ocean Slate")
    );
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_THEME_BASE))
        .unwrap_or_else(|e| panic!("select plugin theme: {e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.shell.settings.v5.selected_theme_id, ACME_THEME_ID);
    assert_eq!(state.0.shell.theme, UiTheme::Light);
    assert!(state.0.shell.settings.open_dropdown.is_none());
}

fn assert_acme_disabled_and_reloaded(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    settings_path: &Path,
) {
    assert!(!has_acme_command(session));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert!(snap.find_plugin_theme(ACME_THEME_ID).is_none());
        assert!(snap.plugin_themes().is_empty());
        assert!(snap.dynamic_tools().formatters.is_empty());
        assert!(snap.dynamic_tools().lsp_servers.is_empty());
        assert!(
            crate::workbench_app::services::format_service::resolve_formatter_command_with_plugins(
                "{}",
                "demo.acme",
                Some(snap.dynamic_tools()),
            )
            .is_none()
        );
        assert_ne!(state.0.shell.settings.v5.selected_theme_id, ACME_THEME_ID);
        assert!(
            !state
                .0
                .shell
                .settings
                .draft_session
                .as_ref()
                .is_some_and(|s| s.is_dirty()),
            "disabling an active plugin theme must persist fallback with zero dirty draft"
        );
    }
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::AppearanceGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("back to appearance: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::TOGGLE_DROPDOWN | SettingsDropdownId::Theme as u64,
        ))
        .unwrap_or_else(|e| panic!("reopen theme dropdown: {e}"));
    let dropdown = NodeKey::from_str("kode/settings/dropdown_menu");
    assert!(!has_slot(session, dropdown.child(7)), "disabled plugin theme lingered");

    let (has_sep, has_item, _) = editor_menu_snapshot(std::rc::Rc::clone(&session.controller));
    assert!(!has_sep, "disabled plugin separator lingered");
    assert!(!has_item, "disabled plugin menu row lingered");

    let disk_off = fs::read_to_string(settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(PluginSettingsConfig::hydrate_from_jsonc(&disk_off).disabled.contains(ACME_PLUGIN_ID));
    assert!(
        disk_off.contains("\"kode-light\"") || disk_off.contains("\"kode-dark\""),
        "expected fallback theme persisted to settings.jsonc, got: {disk_off}"
    );
    open_plugins_page(session);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_RELOAD))
        .unwrap_or_else(|e| panic!("reload: {e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let c = state.0.controller.borrow();
    assert!(c.plugin_snapshot().plugin_themes().is_empty());
    assert!(c.plugin_snapshot().dynamic_tools().formatters.is_empty());
    assert!(c.plugin_snapshot().dynamic_tools().lsp_servers.is_empty());
}

#[test]
fn full_ecosystem_plugin_enable_live_dispatch_disable_reload() {
    let (_root, settings_path, mut session, idx) = make_session("eco-e2e");

    // Privileged capabilities (formatter/lsp) keep plugin AwaitingConsent until enabled.
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert_eq!(snap.descriptors[idx].status, PluginLifecycleStatus::AwaitingConsent);
        assert!(snap.dynamic_tools().formatters.is_empty());
        assert!(snap.dynamic_tools().lsp_servers.is_empty());
        assert!(snap.plugin_themes().is_empty());
    }

    open_plugins_page(&mut session);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + idx as u64,
        ))
        .unwrap_or_else(|e| panic!("enable acme-suite: {e}"));
    assert_acme_enabled_live(&mut session);

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::Plugins as u64,
        ))
        .unwrap_or_else(|e| panic!("select plugins: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + idx as u64,
        ))
        .unwrap_or_else(|e| panic!("disable acme-suite: {e}"));
    assert_acme_disabled_and_reloaded(&mut session, &settings_path);
}

#[test]
fn plugin_theme_confinement_and_budget_rejects_escape_and_oversized_files() {
    let root = TempDir::new("theme-sec");
    let plugin_root = root.0.join("plugin");
    let outside = root.0.join("outside.jsonc");
    fs::create_dir_all(&plugin_root).unwrap_or_else(|e| panic!("mkdir plugin: {e}"));
    fs::write(&outside, "{ \"colors\": { \"card\": \"#111111\" } }\n")
        .unwrap_or_else(|e| panic!("write outside: {e}"));
    let bad_ext = plugin_root.join("theme.txt");
    fs::write(&bad_ext, "{ \"colors\": { \"card\": \"#111111\" } }\n")
        .unwrap_or_else(|e| panic!("write bad_ext: {e}"));
    let bad_include = plugin_root.join("escape.jsonc");
    fs::write(&bad_include, "{ \"include\": \"../outside.jsonc\" }\n")
        .unwrap_or_else(|e| panic!("write escape: {e}"));
    let huge = plugin_root.join("huge.jsonc");
    let pad = " ".repeat((MAX_THEME_BYTES as usize) + 16);
    fs::write(&huge, format!("{{ \"name\": \"Huge\"{pad} }}\n"))
        .unwrap_or_else(|e| panic!("write huge: {e}"));
    let valid = plugin_root.join("ok.jsonc");
    fs::write(&valid, "{ \"name\": \"Valid\", \"colors\": { \"card\": \"#1E1F22\" } }\n")
        .unwrap_or_else(|e| panic!("write valid: {e}"));

    let mut catalog = ThemeCatalogSnapshot::load(None);
    assert_eq!(catalog.entries.len(), KodeThemeId::ALL.len());
    assert!(catalog.apply_plugin_theme(PluginThemeSource {
        plugin_id: "sec", theme_id: "txt", label: "Bad Ext",
        plugin_root: &plugin_root, theme_path: &bad_ext,
    }).is_err());
    assert!(catalog.apply_plugin_theme(PluginThemeSource {
        plugin_id: "sec", theme_id: "outside", label: "Outside",
        plugin_root: &plugin_root, theme_path: &outside,
    }).is_err());
    assert!(catalog.apply_plugin_theme(PluginThemeSource {
        plugin_id: "sec", theme_id: "inc", label: "Escape Inc",
        plugin_root: &plugin_root, theme_path: &bad_include,
    }).is_err());
    assert!(catalog.apply_plugin_theme(PluginThemeSource {
        plugin_id: "sec", theme_id: "huge", label: "Huge",
        plugin_root: &plugin_root, theme_path: &huge,
    }).is_err());
    assert_eq!(catalog.plugin_entries().count(), 0);
    assert_eq!(catalog.problems.len(), 4);

    let loaded_id = catalog.apply_plugin_theme(PluginThemeSource {
        plugin_id: "sec", theme_id: "ok", label: "Valid Theme",
        plugin_root: &plugin_root, theme_path: &valid,
    }).unwrap_or_else(|e| panic!("valid theme should load: {e}"));
    assert_eq!(loaded_id, "plugin:sec:ok");
    assert_eq!(catalog.plugin_entries().count(), 1);
    catalog.remove_plugin_themes();
    assert_eq!(catalog.plugin_entries().count(), 0);
    assert_eq!(catalog.entries.len(), KodeThemeId::ALL.len());
}
