// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end integration tests for user plugins across Settings, Palette, and Status Bar.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::plugins::PluginConfigState;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::schema::SettingsPageId;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenMode};
use crate::workbench_app::services::plugin_service::{PluginFilterTab, PluginService};
use crate::workbench_app::shell_state::plugins_config::PluginSettingsConfig;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("kode-w26-plug-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_hello_ext(user_plugins: &std::path::Path) {
    let dir = user_plugins.join("hello-ext");
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir hello-ext: {e}"));
    let toml = "schema_version = 1\nid = \"hello-ext\"\nname = \"Hello Extension\"\nversion = \"0.1.0\"\ndescription = \"Integration test extension\"\nauthor = \"kongweiguang\"\ncapabilities = [\"ui.contribution\", \"commands.register\"]\n[[commands]]\nid = \"hello-ext.ping\"\ntitle = \"Hello Extension: Ping\"\n[[status_bar_items]]\nid = \"hello-ext.status\"\ntext = \"EXT:OK\"\ntooltip = \"Hello Extension status\"\n";
    fs::write(dir.join("plugin.toml"), toml).unwrap_or_else(|e| panic!("write plugin.toml: {e}"));
}

fn open_plugins_page(session: &mut crate::fixture::WorkbenchSession<HeadlessHost>) {
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::Plugins as u64,
        ))
        .unwrap_or_else(|e| panic!("select plugins page: {e}"));
}

fn has_hello_command(session: &crate::fixture::WorkbenchSession<HeadlessHost>) -> bool {
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    state.0.shell.w6.quick_open.items.iter().any(|item| matches!(
        &item.kind,
        QuickOpenItemKind::PluginCommand { title, .. } if title == "Hello Extension: Ping"
    ))
}

#[test]
fn tempdir_plugin_loads_surfaces_in_palette_and_statusbar_and_persists_toggle() {
    let root = TempDir::new("e2e");
    let user_plugins = root.0.join("user-plugins");
    write_hello_ext(&user_plugins);
    let settings_path = root.0.join("settings.jsonc");
    fs::write(&settings_path, "{\n  \"plugins.autoActivate\": true\n}\n")
        .unwrap_or_else(|e| panic!("write settings: {e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::load_from_startup_path(&settings_path),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &root.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    let hello_idx = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut controller = state.0.controller.borrow_mut();
        controller.plugin_service =
            PluginService::with_dirs(Some(user_plugins), None, &PluginConfigState::default(), false);
        controller
            .plugin_snapshot()
            .descriptors
            .iter()
            .position(|d| d.manifest.id.as_str() == "hello-ext")
            .unwrap_or_else(|| panic!("hello-ext not discovered"))
    };

    open_plugins_page(&mut session);
    let body = NodeKey::from_str("kode/settings/card").child(2).child(2).child(3);
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == body.child(10)), "toolbar card missing");
    assert!(slots.iter().any(|s| s.key == body.child(20)), "plugin list card missing");
    assert!(slots.iter().any(|s| s.key == body.child(30)), "detail card missing");

    session.dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_USER)).unwrap_or_else(|e| panic!("{e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert_eq!(snap.filter, PluginFilterTab::User);
        assert_eq!(snap.filtered_descriptors("").len(), 1);
        assert!(snap.contributions.status_bar_items.iter().any(|s| s.text == "EXT:OK"));
    }

    let commands_idx = QuickOpenMode::ALL.iter().position(|m| *m == QuickOpenMode::Commands).unwrap_or(2) as u64;
    session.dispatch_message(WorkbenchMsg::OpenQuickOpen(commands_idx)).unwrap_or_else(|e| panic!("{e}"));
    assert!(has_hello_command(&session));

    open_plugins_page(&mut session);
    session.dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TOGGLE_BASE + hello_idx as u64)).unwrap_or_else(|e| panic!("{e}"));
    assert!(!has_hello_command(&session));
    let disk_off = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(PluginSettingsConfig::hydrate_from_jsonc(&disk_off).disabled.contains("hello-ext"));

    session.dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TOGGLE_BASE + hello_idx as u64)).unwrap_or_else(|e| panic!("{e}"));
    assert!(has_hello_command(&session));
    let disk_on = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(!PluginSettingsConfig::hydrate_from_jsonc(&disk_on).disabled.contains("hello-ext"));
}
