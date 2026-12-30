// @author kongweiguang
#![deny(unsafe_code)]

//! Integration tests verifying live custom plugin `.jsonc` palettes in `ThemeStyleSets`,
//! disable/remove fallback persistence, and live `editor/context` menu contributions.

use std::fs;
use std::path::Path;

use kode_core::plugins::{PluginConfigState, PluginLifecycleStatus};
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::super::dropdown::SettingsDropdownId;
use super::super::schema::SettingsPageId;
use super::TempDir;
use crate::theme::compat_colors::rgb;
use crate::theme::KodeThemeId;
use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::services::plugin_service::PluginService;
use crate::workbench_app::shell_state::plugins_config::PluginSettingsConfig;
use crate::workbench_app::shell_state::{ActiveInput, SettingsState};
use crate::workbench_app::theme::UiTheme;

const PLUGIN_ID: &str = "emerald-pack";
const THEME_CATALOG_ID: &str = "plugin:emerald-pack:nocturne";

fn write_emerald_plugin(user_plugins: &Path) {
    let dir = user_plugins.join(PLUGIN_ID);
    let themes_dir = dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap_or_else(|e| panic!("mkdir emerald-pack: {e}"));
    let theme_jsonc = r##"{
  // Custom emerald/amber dark theme with distinct surface roles and one malformed token.
  "name": "Emerald Nocturne",
  "base": "kode-dark",
  "dark": true,
  "unknown_ignored": true,
  "colors": {
    "background": "#0B1614",
    "surface": "#10201C",
    "panel_background": "#122621",
    "sidebar_background": "#0E1D19",
    "editor_background": "#0A1412",
    "titlebar_background": "#081210",
    "statusbar_background": "#091815",
    "border": "#1E3A33",
    "foreground": "#E6F4F1",
    "foreground_muted": "#8AB0A7",
    "accent": "#10B981",
    "accent_hover": "#34D399",
    "selection_background": "#1B4D3E",
    "selection_foreground": "#F0FDF4",
    "syntax_keyword": "#F59E0B",
    "syntax_string": "#6EE7B7",
    "syntax_comment": "#6B8E85",
    "syntax_function": "#38BDF8",
    "syntax_type": "#C084FC",
    "syntax_number": "#FB7185",
    "invalid_ignored": "#ZZZZZZ",
  },
}
"##;
    fs::write(themes_dir.join("nocturne.jsonc"), theme_jsonc)
        .unwrap_or_else(|e| panic!("write nocturne.jsonc: {e}"));
    let toml = r#"schema_version = 1
id = "emerald-pack"
name = "Emerald Pack"
version = "1.0.0"
description = "Custom emerald/amber palette and editor context action"
author = "kongweiguang"
capabilities = ["ui.contribution", "commands.register", "themes.register"]

[[commands]]
id = "emerald-pack.inspect"
title = "Emerald: Inspect Selection"
category = "Emerald"

[[context_menu_items]]
id = "emerald-pack.ctx.inspect"
menu = "editor"
command_id = "emerald-pack.inspect"
title = "Emerald: Inspect"
group = "extensions"
order = 5

[[themes]]
id = "nocturne"
label = "Emerald Nocturne"
path = "themes/nocturne.jsonc"
"#;
    fs::write(dir.join("plugin.toml"), toml).unwrap_or_else(|e| panic!("write plugin.toml: {e}"));
}

fn make_session(
    tag: &str,
    settings_jsonc: &str,
) -> (
    TempDir,
    std::path::PathBuf,
    std::path::PathBuf,
    crate::fixture::WorkbenchSession<HeadlessHost>,
    usize,
) {
    let root = TempDir::new(tag);
    let user_plugins = root.0.join("user-plugins");
    write_emerald_plugin(&user_plugins);
    let settings_path = root.0.join("settings.jsonc");
    fs::write(&settings_path, settings_jsonc).unwrap_or_else(|e| panic!("write settings: {e}"));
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
            Some(user_plugins.clone()),
            None,
            &PluginConfigState::default(),
            false,
        );
        controller
            .plugin_snapshot()
            .descriptors
            .iter()
            .position(|d| d.manifest.id.as_str() == PLUGIN_ID)
            .unwrap_or_else(|| panic!("emerald-pack not discovered"))
    };
    (root, user_plugins, settings_path, session, idx)
}

#[test]
#[allow(clippy::too_many_lines, reason = "End-to-end live custom theme, quad, and fallback assertions")]
fn custom_plugin_theme_applies_live_colors_in_palette_and_style_sets() {
    let (_root, _user_plugins, settings_path, mut session, idx) =
        make_session("custom-live", "{\n  \"plugins.autoActivate\": true\n}\n");

    let dark_tokens = KodeThemeId::KodeDark.tokens();
    let (builtin_editor_bg, builtin_sidebar_bg, builtin_accent) =
        (dark_tokens.card, dark_tokens.chrome, dark_tokens.accent);

    // Declarative user plugin auto-activates with theme loaded and warning recorded for bad hex.
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let desc = &c.plugin_snapshot().descriptors[idx];
        assert_eq!(desc.status, PluginLifecycleStatus::Enabled);
        let entry = c
            .plugin_snapshot()
            .find_plugin_theme(THEME_CATALOG_ID)
            .unwrap_or_else(|| panic!("emerald theme missing from catalog"));
        assert_eq!(entry.palette.editor_bg(), rgb(0x0A, 0x14, 0x12));
        assert_eq!(entry.palette.sidebar_bg(), rgb(0x0E, 0x1D, 0x19));
        assert_eq!(entry.palette.panel_bg(), rgb(0x12, 0x26, 0x21));
        assert_eq!(entry.palette.titlebar_bg(), rgb(0x08, 0x12, 0x10));
        assert_eq!(entry.palette.statusbar_bg(), rgb(0x09, 0x18, 0x15));
        assert_eq!(entry.palette.accent_hover(), rgb(0x34, 0xD3, 0x99));
        assert_eq!(entry.palette.raw.accent, rgb(0x10, 0xB9, 0x81));
        assert_eq!(entry.palette.raw.selected, rgb(0x1B, 0x4D, 0x3E));
        assert_eq!(entry.palette.raw.ident, rgb(0xF0, 0xFD, 0xF4));
        assert_eq!(entry.palette.raw.syntax.kw, rgb(0xF5, 0x9E, 0x0B));
        assert_ne!(entry.palette.editor_bg(), builtin_editor_bg);
        assert_ne!(entry.palette.sidebar_bg(), builtin_sidebar_bg);
        assert_ne!(entry.palette.raw.accent, builtin_accent);
    }

    // Select custom theme via Settings -> Appearance dropdown.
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
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_THEME_BASE))
        .unwrap_or_else(|e| panic!("apply plugin theme: {e}"));

    // Trigger live palette sync + frame rebuild so ThemeStyleSets emits token-backed styles.
    session.sync_palette().unwrap_or_else(|e| panic!("sync palette: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild frame: {e}"));

    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.shell.settings.v5.selected_theme_id, THEME_CATALOG_ID);
    assert_eq!(state.0.shell.theme, UiTheme::Dark);
    let active_palette = {
        let c = state.0.controller.borrow();
        crate::workbench_app::theme::active_palette_for_state(&c, &state.0)
    };
    assert_eq!(
        active_palette.get(crate::workbench_app::theme::KodeThemeSlots::EDITOR_BG),
        Some(rgb(0x0A, 0x14, 0x12))
    );
    assert_eq!(
        active_palette.get(crate::workbench_app::theme::KodeThemeSlots::SIDEBAR_BG),
        Some(rgb(0x0E, 0x1D, 0x19))
    );
    assert_eq!(
        active_palette.get(crate::workbench_app::theme::KodeThemeSlots::PANEL_BG),
        Some(rgb(0x12, 0x26, 0x21))
    );
    assert_eq!(
        active_palette.get(crate::workbench_app::theme::KodeThemeSlots::TITLEBAR_BG),
        Some(rgb(0x08, 0x12, 0x10))
    );
    assert_eq!(
        active_palette.get(crate::workbench_app::theme::KodeThemeSlots::STATUSBAR_BG),
        Some(rgb(0x09, 0x18, 0x15))
    );
    assert_eq!(
        active_palette.get(kpui::kit::ThemeColor::SLOT_ACCENT),
        Some(rgb(0x10, 0xB9, 0x81))
    );
    assert_eq!(
        active_palette.get(kpui::kit::ThemeColor::SLOT_SYNTAX_KEYWORD),
        Some(rgb(0xF5, 0x9E, 0x0B))
    );
    let _ = state;

    // Confirm rendered frame plan contains the custom emerald editor and sidebar quads, NOT dark base.
    let quads = session.runtime.frame_plan().quads();
    let editor_bg_px = rgb(0x0A, 0x14, 0x12).0;
    let sidebar_bg_px = rgb(0x0E, 0x1D, 0x19).0;
    let titlebar_bg_px = rgb(0x08, 0x12, 0x10).0;
    let statusbar_bg_px = rgb(0x09, 0x18, 0x15).0;
    assert!(
        quads.iter().any(|q| q.bg_color_a == editor_bg_px),
        "live frame plan missing custom editor_background quad"
    );
    assert!(
        quads.iter().any(|q| q.bg_color_a == sidebar_bg_px),
        "live frame plan missing custom sidebar_background quad"
    );
    assert!(
        quads.iter().any(|q| q.bg_color_a == titlebar_bg_px),
        "live frame plan missing custom titlebar_background quad"
    );
    assert!(
        quads.iter().any(|q| q.bg_color_a == statusbar_bg_px),
        "live frame plan missing custom statusbar_background quad"
    );

    // Disabling the plugin falls back cleanly to built-in dark theme and persists to settings.jsonc.
    // Settings is already open, so navigate straight to the Plugins page without toggling it shut.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::Plugins as u64,
        ))
        .unwrap_or_else(|e| panic!("select plugins page: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + idx as u64,
        ))
        .unwrap_or_else(|e| panic!("disable emerald-pack: {e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.shell.settings.v5.selected_theme_id, "kode-dark");
    assert!(
        !state
            .0
            .shell
            .settings
            .draft_session
            .as_ref()
            .is_some_and(|s| s.is_dirty()),
        "fallback must leave zero dirty draft"
    );
    let disk = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(PluginSettingsConfig::hydrate_from_jsonc(&disk).disabled.contains(PLUGIN_ID));
    assert!(disk.contains("\"kode-dark\""), "expected persisted fallback: {disk}");
}

#[test]
fn plugin_theme_dark_false_without_base_uses_light_defaults_and_reload_fallback() {
    let root = TempDir::new("light-default");
    let user_plugins = root.0.join("user-plugins");
    let dir = user_plugins.join("mint-light");
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        dir.join("mint.jsonc"),
        "{ \"name\": \"Mint\", \"dark\": false, \"colors\": { \"accent\": \"#059669\" } }\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        dir.join("plugin.toml"),
        "schema_version = 1\nid = \"mint-light\"\nname = \"Mint Light\"\ncapabilities = [\"themes.register\"]\n[[themes]]\nid = \"mint\"\nlabel = \"Mint\"\npath = \"mint.jsonc\"\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let settings_path = root.0.join("settings.jsonc");
    fs::write(
        &settings_path,
        "{\n  \"plugins.autoActivate\": true,\n  \"workbench.colorTheme\": \"plugin:mint-light:mint\"\n}\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::load_from_startup_path(&settings_path),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &root.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut c = state.0.controller.borrow_mut();
        c.plugin_service = PluginService::with_dirs(
            Some(user_plugins),
            None,
            &PluginConfigState::default(),
            false,
        );
        let entry = c
            .plugin_snapshot()
            .find_plugin_theme("plugin:mint-light:mint")
            .unwrap_or_else(|| panic!("mint theme missing"));
        assert!(!entry.palette.raw.dark);
        assert_eq!(entry.palette.editor_bg(), KodeThemeId::KodeLight.tokens().card);
        assert_eq!(entry.palette.raw.accent, rgb(0x05, 0x96, 0x69));
    }

    // settings.jsonc hydrated the plugin theme id directly on startup.
    assert_eq!(
        session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.settings.v5.selected_theme_id,
        "plugin:mint-light:mint"
    );

    // Remove plugin directory on disk and reload from Settings -> Plugins -> active plugin theme falls back and persists.
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::Plugins as u64,
        ))
        .unwrap_or_else(|e| panic!("select plugins page: {e}"));
    fs::remove_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_RELOAD))
        .unwrap_or_else(|e| panic!("reload after uninstall: {e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.shell.settings.v5.selected_theme_id, "kode-dark");
    let disk = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(disk.contains("\"kode-dark\""), "expected fallback persisted: {disk}");
}

fn probe_editor_menu(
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
    let mut rt = AppRuntime::new(MenuProbe { inner }, HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("probe rt: {e}"));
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
    let menu = NodeKey::from_str("kode/editor_menu/menu");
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

#[test]
fn plugin_editor_context_menu_item_renders_invokes_and_cleans_up_on_disable() {
    let (_root, _user_plugins, _settings_path, mut session, idx) =
        make_session("ctx-menu", "{\n  \"plugins.autoActivate\": true\n}\n");

    let (has_sep, has_item, label) = probe_editor_menu(std::rc::Rc::clone(&session.controller));
    assert!(has_sep, "plugin context menu separator missing");
    assert!(has_item, "plugin context menu row missing");
    assert_eq!(label.as_deref(), Some("Emerald: Inspect"));
    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::PluginItem(0).encode(),
        ))
        .unwrap_or_else(|e| panic!("invoke plugin context menu item: {e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            state.0.shell.notice.as_deref(),
            Some("[emerald-pack] Emerald: Inspect")
        );
        assert_eq!(state.0.shell.active_input, ActiveInput::Editor);
    }

    // Disabling the plugin removes the menu contribution cleanly from the rendered menu.
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::Plugins as u64,
        ))
        .unwrap_or_else(|e| panic!("select plugins page: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + idx as u64,
        ))
        .unwrap_or_else(|e| panic!("disable emerald-pack: {e}"));
    let (has_sep_after, has_item_after, _) =
        probe_editor_menu(std::rc::Rc::clone(&session.controller));
    assert!(!has_sep_after, "disabled plugin separator lingered");
    assert!(!has_item_after, "disabled plugin context menu item lingered");
}
