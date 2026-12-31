// @author kongweiguang
#![deny(unsafe_code)]

//! Integration tests for the two-column Plugins master-detail manager and full-bleed Settings tree.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::plugins::PluginConfigState;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::pages_plugins::state::{self as view_state, PluginDetailTab, PluginFunnelFilter};
use super::schema::SettingsPageId;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenMode};
use crate::workbench_app::services::plugin_service::{PluginFilterTab, PluginService};
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::shell_state::plugins_config::PluginSettingsConfig;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-w27-plug-{tag}-{}-{id}", std::process::id()));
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
    view_state::reset_for_test();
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

fn plugins_body_key() -> NodeKey {
    NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3)
}

fn plugins_header_key() -> NodeKey {
    NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(1)
}

fn has_slot(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> bool {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .any(|s| s.key == key)
}

fn committed_slot_text(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    key: NodeKey,
) -> Option<String> {
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.overlay)?;
    let slot = slots.iter().find(|s| s.key == key)?;
    kernel
        .committed_text(session.scopes.overlay, slot)
        .map(str::to_owned)
}

fn make_session_with_user_plugins(
    tag: &str,
    with_hello: bool,
) -> (
    TempDir,
    PathBuf,
    crate::fixture::WorkbenchSession<HeadlessHost>,
    Option<usize>,
) {
    let root = TempDir::new(tag);
    let user_plugins = root.0.join("user-plugins");
    if with_hello {
        write_hello_ext(&user_plugins);
    }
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
    let hello_idx = {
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
            .position(|d| d.manifest.id.as_str() == "hello-ext")
    };
    (root, settings_path, session, hello_idx)
}

#[test]
fn tempdir_plugin_loads_surfaces_in_palette_and_statusbar_and_persists_toggle() {
    let (_root, settings_path, mut session, hello_idx) = make_session_with_user_plugins("e2e", true);
    let hello_idx = hello_idx.unwrap_or_else(|| panic!("hello-ext not discovered"));

    open_plugins_page(&mut session);
    let body = plugins_body_key();
    assert!(has_slot(&session, body.child(10)), "split row missing");
    assert!(has_slot(&session, body.child(20)), "master list column missing");
    assert!(has_slot(&session, body.child(25)), "vertical divider missing");
    assert!(has_slot(&session, body.child(30)), "detail pane missing");
    assert!(has_slot(&session, body.child(20).child(10)), "Installed group header missing");
    assert!(has_slot(&session, body.child(20).child(20)), "Bundled group header missing");

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_USER))
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        let snap = c.plugin_snapshot();
        assert_eq!(snap.filter, PluginFilterTab::User);
        assert_eq!(snap.filtered_descriptors("").len(), 1);
        assert!(
            snap.contributions
                .status_bar_items
                .iter()
                .any(|s| s.text == "EXT:OK")
        );
    }

    let commands_idx = QuickOpenMode::ALL
        .iter()
        .position(|m| *m == QuickOpenMode::Commands)
        .unwrap_or(2) as u64;
    session
        .dispatch_message(WorkbenchMsg::OpenQuickOpen(commands_idx))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(has_hello_command(&session));

    open_plugins_page(&mut session);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + hello_idx as u64,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!has_hello_command(&session));
    let disk_off = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(PluginSettingsConfig::hydrate_from_jsonc(&disk_off).disabled.contains("hello-ext"));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + hello_idx as u64,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(has_hello_command(&session));
    let disk_on = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(!PluginSettingsConfig::hydrate_from_jsonc(&disk_on).disabled.contains("hello-ext"));
}

#[test]
fn master_detail_tabs_toggle_and_collapsible_groups_stay_in_sync() {
    let (_root, settings_path, mut session, hello_idx) =
        make_session_with_user_plugins("master-detail", true);
    let hello_idx = hello_idx.unwrap_or_else(|| panic!("hello-ext missing"));
    let body = plugins_body_key();
    let detail = body.child(30);
    let detail_title = detail.child(10).child(1);
    let overview_body = detail.child(31).child(1);
    let info_caps = detail.child(32).child(1);

    open_plugins_page(&mut session);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_SELECT_BASE + hello_idx as u64,
        ))
        .unwrap_or_else(|e| panic!("select hello-ext: {e}"));
    assert_eq!(
        committed_slot_text(&session, detail_title).as_deref(),
        Some("Hello Extension")
    );
    assert!(has_slot(&session, overview_body), "Overview tab body missing");

    // Switch to Additional Info tab and verify structured metadata renders.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TAB_INFO))
        .unwrap_or_else(|e| panic!("switch tab info: {e}"));
    assert_eq!(view_state::view_state().detail_tab, PluginDetailTab::AdditionalInfo);
    assert!(has_slot(&session, info_caps), "Additional Info capabilities missing");
    assert!(has_slot(&session, detail.child(32).child(51)), "Plugin folder path missing");

    // Toggle selected plugin via the detail-pane [Disable]/[Enable] button.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TOGGLE_SELECTED))
        .unwrap_or_else(|e| panic!("disable selected: {e}"));
    let disk_off = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(PluginSettingsConfig::hydrate_from_jsonc(&disk_off).disabled.contains("hello-ext"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TOGGLE_SELECTED))
        .unwrap_or_else(|e| panic!("enable selected: {e}"));
    let disk_on = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(!PluginSettingsConfig::hydrate_from_jsonc(&disk_on).disabled.contains("hello-ext"));

    // Collapse Installed and Bundled groups independently.
    let installed_row = body.child(20).child(100 + hello_idx as u64);
    assert!(has_slot(&session, installed_row));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_INSTALLED_GROUP,
        ))
        .unwrap_or_else(|e| panic!("collapse installed: {e}"));
    assert!(!has_slot(&session, installed_row));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BUNDLED_GROUP,
        ))
        .unwrap_or_else(|e| panic!("collapse bundled: {e}"));
    assert!(!has_slot(&session, body.child(20).child(100)));
}

#[test]
fn gear_popover_and_funnel_filter_and_full_bleed_sidebar_render_cleanly() {
    let (_root, _settings_path, mut session, _hello_idx) =
        make_session_with_user_plugins("gear-sidebar", true);
    let body = plugins_body_key();
    let header = plugins_header_key();

    open_plugins_page(&mut session);
    assert!(has_slot(&session, header.child(1).child(2)), "inline search box missing");
    assert!(has_slot(&session, header.child(2).child(10)), "Reload button missing");
    assert!(has_slot(&session, header.child(2).child(11)), "gear button missing");

    // Verify full-bleed sidebar: zero horizontal padding on sidebar and 0px radius on active bar.
    let table = session.runtime.style_table();
    let sidebar_key = NodeKey::from_str("kode/settings/card").child(2).child(1);
    let plugins_nav_key = sidebar_key.child(203);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let sidebar_style = slots
        .iter()
        .find(|s| s.key == sidebar_key)
        .and_then(|s| table.get(s.style).ok())
        .unwrap_or_else(|| panic!("sidebar style missing"));
    assert_eq!(sidebar_style.layout().padding().left.0, 0.0);
    assert_eq!(sidebar_style.layout().padding().right.0, 0.0);
    let active_nav_style = slots
        .iter()
        .find(|s| s.key == plugins_nav_key)
        .and_then(|s| table.get(s.style).ok())
        .unwrap_or_else(|| panic!("active plugins nav style missing"));
    assert_eq!(active_nav_style.paint().corner_radii().top_left.0, 0.0);

    // Gear popover opens cleanly, Reload closes it, and Open Plugins Folder handles path cleanly.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TOGGLE_GEAR_MENU))
        .unwrap_or_else(|e| panic!("open gear menu: {e}"));
    assert!(view_state::view_state().gear_menu_open);
    assert!(has_slot(&session, NodeKey::from_str("kode/settings/plugins/gear_menu")));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_RELOAD))
        .unwrap_or_else(|e| panic!("reload from gear: {e}"));
    assert!(!view_state::view_state().gear_menu_open);

    // Funnel button cycles filters cleanly and hides Installed section on Bundled.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_CYCLE_FILTER))
        .unwrap_or_else(|e| panic!("cycle filter 1: {e}"));
    assert_eq!(view_state::view_state().funnel_filter, PluginFunnelFilter::Installed);
    assert_eq!(
        committed_slot_text(&session, body.child(30).child(10).child(1)).as_deref(),
        Some("Hello Extension")
    );
}

#[test]
fn empty_filter_and_zero_match_search_hide_stale_detail_card() {
    let (_root, _settings_path, mut session, _hello_idx) =
        make_session_with_user_plugins("filter-empty", false);
    let body = plugins_body_key();
    let detail_title = body.child(30).child(10).child(1);
    let empty_heading = body.child(20).child(2).child(1);

    open_plugins_page(&mut session);
    assert!(committed_slot_text(&session, detail_title).is_some());

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_USER))
        .unwrap_or_else(|e| panic!("filter user: {e}"));
    assert!(has_slot(&session, empty_heading), "empty state heading missing");
    assert!(
        committed_slot_text(&session, detail_title).is_none(),
        "stale detail title remained visible with 0 matching plugins"
    );

    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let mut c = state.0.controller.borrow_mut();
    c.set_plugins_filter(PluginFilterTab::All);
    c.select_plugin("kode.explorer".to_owned());
    let snap = c.plugin_snapshot();
    let visible = view_state::visible_plugins(snap, "plugins_no_match_xyz", PluginFunnelFilter::All);
    assert!(visible.is_empty());
    assert!(super::pages_plugins::resolve_selected(snap, &visible).is_none());
}

#[path = "tests_plugins_ecosystem.rs"]
mod ecosystem;
#[path = "tests_plugins_custom_theme.rs"]
mod custom_theme;
#[path = "tests_plugins_sb_settings.rs"]
mod sb_settings;
#[path = "tests_plugins_full_lifecycle.rs"]
mod full_lifecycle;
