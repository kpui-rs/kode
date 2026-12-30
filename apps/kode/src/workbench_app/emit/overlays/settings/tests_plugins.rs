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

fn plugins_body_key() -> NodeKey {
    NodeKey::from_str("kode/settings/card").child(2).child(2).child(3)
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
) -> (TempDir, PathBuf, crate::fixture::WorkbenchSession<HeadlessHost>, Option<usize>) {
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
        controller.plugin_service =
            PluginService::with_dirs(Some(user_plugins), None, &PluginConfigState::default(), false);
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

#[test]
fn switching_filter_to_user_updates_detail_card_and_never_shows_stale_builtin() {
    let (_root, _settings_path, mut session, _hello_idx) = make_session_with_user_plugins("filter-user", true);
    let body = plugins_body_key();
    let detail_heading = body.child(30).child(1);

    open_plugins_page(&mut session);
    // Explicitly select built-in File Explorer (kode.explorer) first to reproduce the stale bug.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_SELECT_BASE))
        .unwrap_or_else(|e| panic!("select explorer: {e}"));
    assert_eq!(
        committed_slot_text(&session, detail_heading).as_deref(),
        Some("File Explorer (kode.explorer)")
    );

    // Switching to User must sync reducer selection AND update the detail card immediately.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_USER))
        .unwrap_or_else(|e| panic!("filter user: {e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let c = state.0.controller.borrow();
        assert_eq!(c.plugin_snapshot().selected_id.as_deref(), Some("hello-ext"));
    }
    assert_eq!(
        committed_slot_text(&session, detail_heading).as_deref(),
        Some("Hello Extension (hello-ext)")
    );

    // Switching back to All keeps hello-ext valid and allows selecting another plugin cleanly.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_ALL))
        .unwrap_or_else(|e| panic!("filter all: {e}"));
    assert_eq!(
        committed_slot_text(&session, detail_heading).as_deref(),
        Some("Hello Extension (hello-ext)")
    );
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_SELECT_BASE + 1))
        .unwrap_or_else(|e| panic!("select git: {e}"));
    assert_eq!(
        committed_slot_text(&session, detail_heading).as_deref(),
        Some("Git Integration (kode.git)")
    );
    assert!(
        session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or(&[])
            .iter()
            .any(|s| s.key == body.child(40)),
        "bottom clearance spacer missing"
    );
}

#[test]
fn empty_filter_and_zero_match_search_hide_stale_detail_card() {
    let (_root, _settings_path, mut session, _hello_idx) =
        make_session_with_user_plugins("filter-empty", false);
    let body = plugins_body_key();
    let detail_card = body.child(30);
    let empty_heading = body.child(20).child(1);
    let empty_hint = body.child(20).child(2);

    open_plugins_page(&mut session);
    assert!(
        committed_slot_text(&session, detail_card.child(1))
            .is_some_and(|t| t.contains("kode.explorer")),
        "expected initial built-in detail card"
    );

    // With no user plugins installed, User filter must render empty state and drop detail card.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_USER))
        .unwrap_or_else(|e| panic!("filter user: {e}"));
    assert!(
        committed_slot_text(&session, empty_heading).is_some(),
        "expected empty-state heading"
    );
    assert!(
        committed_slot_text(&session, empty_hint).is_some(),
        "expected empty-state hint"
    );
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        !slots.iter().any(|s| s.key == detail_card),
        "stale detail card remained visible with 0 matching plugins"
    );

    // With a live Settings search query ("plugins") that matches 0 descriptors while a built-in
    // plugin is still selected, resolve_selected must return None (never a stale detail card).
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut c = state.0.controller.borrow_mut();
        c.set_plugins_filter(PluginFilterTab::All);
        c.select_plugin("kode.explorer".to_owned());
        let snap = c.plugin_snapshot();
        let visible = snap.filtered_descriptors("plugins");
        assert!(visible.is_empty());
        assert!(
            super::pages_plugins::resolve_selected(snap, &visible).is_none(),
            "resolve_selected leaked stale plugin when search matched 0 descriptors"
        );
    }

    // With User filter active while a built-in plugin was previously selected, resolve_selected
    // must also never leak the built-in plugin when no user plugins exist.
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut c = state.0.controller.borrow_mut();
        c.set_plugins_filter(PluginFilterTab::User);
        c.select_plugin("kode.explorer".to_owned());
        let snap = c.plugin_snapshot();
        let visible = snap.filtered_descriptors("");
        assert!(visible.is_empty());
        assert!(super::pages_plugins::resolve_selected(snap, &visible).is_none());
    }
}

#[test]
fn visible_window_keeps_selection_visible_and_scrolls_cleanly() {
    assert_eq!(super::pages_plugins::visible_window(0, 3, 0, None), 0..0);
    assert_eq!(super::pages_plugins::visible_window(8, 3, 0, Some(0)), 0..3);
    assert_eq!(super::pages_plugins::visible_window(8, 3, 0, Some(7)), 5..8);
    assert_eq!(super::pages_plugins::visible_window(8, 3, 2, Some(7)), 2..5);
    assert_eq!(super::pages_plugins::visible_window(8, 3, 99, Some(0)), 5..8);
    assert_eq!(super::pages_plugins::visible_window(2, 3, 0, Some(1)), 0..2);
}

#[test]
fn plugins_list_window_clamps_visible_rows_and_tracks_selection() {
    let (_root, _settings_path, mut session, _hello_idx) =
        make_session_with_user_plugins("window-clamp", true);
    let body = plugins_body_key();
    open_plugins_page(&mut session);

    // At 1280x820, dialog height is capped to 640px so All mode slices to a compact window
    // above the detail card and bottom clearance spacer instead of overflowing the footer.
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let visible_rows = (0_u64..8)
        .filter(|idx| slots.iter().any(|s| s.key == body.child(20).child(100 + idx)))
        .count();
    assert!(
        (1..=3).contains(&visible_rows),
        "expected compact bounded row window, got {visible_rows}"
    );
    assert!(
        slots.iter().any(|s| s.key == body.child(20).child(100)),
        "initially selected kode.explorer (idx 0) should be visible inside the initial window"
    );
    assert!(
        slots.iter().any(|s| s.key == body.child(30)),
        "detail card should remain visible below the bounded row list"
    );
    assert!(
        slots.iter().any(|s| s.key == body.child(40)),
        "bottom clearance spacer missing"
    );

    // Selecting hello-ext via User filter and returning to All keeps idx 7 visible in the window.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_USER))
        .unwrap_or_else(|e| panic!("filter user: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_FILTER_ALL))
        .unwrap_or_else(|e| panic!("filter all: {e}"));
    let slots_after = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        slots_after.iter().any(|s| s.key == body.child(20).child(107)),
        "selected hello-ext (idx 7) should stay visible inside the window after returning to All"
    );
}
