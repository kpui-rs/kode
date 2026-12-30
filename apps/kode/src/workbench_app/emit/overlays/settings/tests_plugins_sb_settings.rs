// @author kongweiguang
#![deny(unsafe_code)]

//! E2E tests for plugin status bar click-to-command, alignment, tooltips, and Settings UI.

use std::fs;
use std::path::Path;

use kode_core::plugins::PluginConfigState;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::super::pages_plugins::state::{self as view_state, PluginDetailTab};
use super::{TempDir, committed_slot_text, has_slot, open_plugins_page, plugins_body_key};
use crate::workbench_app::emit::statusbar::actions::StatusbarMsg;
use crate::workbench_app::emit::statusbar::plugin_item_key;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::services::plugin_service::PluginService;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::shell_state::plugins_config::{PluginSettingValue, PluginSettingsValues};

const PREFS_PLUGIN_ID: &str = "prefs-ext";

fn write_prefs_ext(user_plugins: &Path) {
    let dir = user_plugins.join(PREFS_PLUGIN_ID);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir prefs-ext: {e}"));
    let toml = r#"schema_version = 1
id = "prefs-ext"
name = "Prefs Extension"
version = "0.2.0"
description = "Status bar and settings schema test plugin"
author = "kongweiguang"
capabilities = ["ui.contribution", "commands.register", "settings.section"]

[[commands]]
id = "prefs-ext.inspect"
title = "Prefs Extension: Inspect"
category = "Prefs"

[[status_bar]]
id = "prefs-ext.left"
text = "P:LEFT"
tooltip = "Left aligned status"
alignment = "left"
priority = 10
command = "prefs-ext.inspect"

[[status_bar_items]]
id = "prefs-ext.right"
text = "P:RIGHT"
tooltip = "Right aligned status"
alignment = "right"
priority = 20
command_id = "prefs-ext.inspect"

[[contributes.settings]]
key = "auto_lint"
title = "Auto Lint"
description = "Run lint automatically on save."
type = "boolean"
default = false

[[contributes.settings]]
key = "mode"
title = "Mode"
description = "Lint strictness level."
type = "enum"
options = ["fast", "balanced", "strict"]
default = "fast"

[[contributes.settings]]
key = "endpoint"
title = "Endpoint"
description = "Remote service endpoint."
type = "string"
default = "https://default.invalid"

[[contributes.settings]]
key = "retries"
title = "Retries"
type = "integer"
default = 2
"#;
    fs::write(dir.join("plugin.toml"), toml).unwrap_or_else(|e| panic!("write plugin.toml: {e}"));
}

fn make_session(
    tag: &str,
    initial_settings: &str,
) -> (
    TempDir,
    std::path::PathBuf,
    crate::fixture::WorkbenchSession<HeadlessHost>,
    usize,
) {
    let root = TempDir::new(tag);
    let user_plugins = root.0.join("user-plugins");
    write_prefs_ext(&user_plugins);
    let settings_path = root.0.join("settings.jsonc");
    fs::write(&settings_path, initial_settings)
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
            .position(|d| d.manifest.id.as_str() == PREFS_PLUGIN_ID)
            .unwrap_or_else(|| panic!("prefs-ext not discovered"))
    };
    (root, settings_path, session, idx)
}

fn has_status_slot(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    key: NodeKey,
) -> bool {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.status)
        .unwrap_or(&[])
        .iter()
        .any(|s| s.key == key)
}

fn status_slot_rect(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    key: NodeKey,
) -> kpui::types::Rect<kpui::types::DevicePx> {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.status)
        .unwrap_or_else(|| panic!("missing status slots"));
    let idx = slots
        .iter()
        .position(|s| s.key == key)
        .unwrap_or_else(|| panic!("missing slot {key:?}"));
    let node_id = session
        .runtime
        .kernel()
        .committed_scope_node_id(session.scopes.status, idx)
        .unwrap_or_else(|| panic!("missing node id"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let scopes = session.scopes.all();
    let palette = state.0.shell.theme.palette();
    let input = kpui::runtime::CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        Size::new(Px(1280.0), Px(820.0)),
        kpui::prelude::ScaleFactor::STANDARD_1X,
    );
    let mut pipeline = kpui::runtime::FramePipeline::default();
    let snap = pipeline
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot: {e}"));
    snap.snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("missing bounds for {key:?}"))
}

#[test]
fn plugin_status_bar_items_align_click_to_command_and_remove_on_disable() {
    let (_root, _settings_path, mut session, idx) =
        make_session("sb-e2e", "{\n  \"plugins.autoActivate\": true\n}\n");
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("{e}"));

    let left_key = plugin_item_key(0);
    let right_key = plugin_item_key(1);
    assert!(has_status_slot(&session, left_key), "left plugin status item missing");
    assert!(has_status_slot(&session, right_key), "right plugin status item missing");

    let left_rect = status_slot_rect(&session, left_key);
    let right_rect = status_slot_rect(&session, right_key);
    assert!(
        left_rect.origin.x.0 < right_rect.origin.x.0,
        "expected left item (x={}) to render before right item (x={})",
        left_rect.origin.x.0,
        right_rect.origin.x.0
    );

    // Click the status bar item to invoke its declared plugin command.
    session
        .dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::PluginItem(0)))
        .unwrap_or_else(|e| panic!("click status item: {e}"));
    {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            state.0.shell.notice.as_deref(),
            Some("[prefs-ext] Prefs Extension: Inspect")
        );
        assert!(
            state
                .0
                .shell
                .w6
                .quick_open
                .mru
                .command_rank("prefs-ext.inspect")
                < state.0.shell.w6.quick_open.mru.command_rank("never-run"),
            "invoked status bar command must be recorded in command MRU"
        );
    }

    // Disabling the plugin removes both items immediately from the Status Bar scope.
    open_plugins_page(&mut session);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_TOGGLE_BASE + idx as u64,
        ))
        .unwrap_or_else(|e| panic!("disable prefs-ext: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!has_status_slot(&session, left_key), "left item lingered after disable");
    assert!(!has_status_slot(&session, right_key), "right item lingered after disable");
}

fn assert_rehydrated_prefs(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    settings_path: &Path,
    idx: usize,
) {
    let disk_saved = fs::read_to_string(settings_path).unwrap_or_else(|e| panic!("{e}"));
    let rehydrated = SettingsState::load_from_startup_path(settings_path);
    let vals = PluginSettingsValues::hydrate_from_jsonc(&rehydrated.jsonc_source);
    let fields = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert!(
            !state
                .0
                .shell
                .settings
                .draft_session
                .as_ref()
                .is_some_and(|s| s.is_dirty()),
            "Apply must clear dirty flag"
        );
        let c = state.0.controller.borrow();
        let desc = &c.plugin_snapshot().descriptors[idx];
        super::super::pages_plugins::settings_tab::flatten_plugin_fields(desc)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(vals.resolve(PREFS_PLUGIN_ID, &fields[0]), PluginSettingValue::Bool(true));
    assert_eq!(vals.resolve(PREFS_PLUGIN_ID, &fields[1]), PluginSettingValue::String("balanced".into()));
    assert_eq!(vals.resolve(PREFS_PLUGIN_ID, &fields[2]), PluginSettingValue::String("https://default.invalid".into()));
    assert_eq!(vals.resolve(PREFS_PLUGIN_ID, &fields[3]), PluginSettingValue::Int(3));
    assert!(disk_saved.contains("\"pluginSettings\""), "missing pluginSettings: {disk_saved}");
}

fn open_prefs_settings_tab(session: &mut crate::fixture::WorkbenchSession<HeadlessHost>, idx: usize) {
    open_plugins_page(session);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            plugin_actions::PLUGIN_SELECT_BASE + idx as u64,
        ))
        .unwrap_or_else(|e| panic!("select prefs-ext: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TAB_SETTINGS))
        .unwrap_or_else(|e| panic!("open settings tab: {e}"));
}

#[test]
fn plugin_settings_tab_edits_cancel_apply_and_rehydrate_from_settings_jsonc() {
    let (_root, settings_path, mut session, idx) =
        make_session("settings-e2e", "{\n  \"plugins.autoActivate\": true\n}\n");
    let detail = plugins_body_key().child(30);
    let settings_tab_btn = detail.child(20).child(3);
    let settings_body = detail.child(33);

    open_prefs_settings_tab(&mut session, idx);
    assert!(has_slot(&session, settings_tab_btn), "Settings 3rd tab missing");
    assert_eq!(
        committed_slot_text(&session, settings_tab_btn.child(1)).as_deref(),
        Some("Settings")
    );
    assert_eq!(view_state::view_state().detail_tab, PluginDetailTab::Settings);
    for slot_id in 200..=203 {
        assert!(has_slot(&session, settings_body.child(slot_id)), "field {slot_id} missing");
    }

    // Toggle bool, cycle enum, then Cancel -> disk must remain untouched.
    for offset in [0, 1] {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_SETTING_EDIT_BASE + offset))
            .unwrap_or_else(|e| panic!("edit {offset}: {e}"));
    }
    assert!(
        session.runtime.state().unwrap_or_else(|e| panic!("{e}"))
            .0.shell.settings.draft_session.as_ref().is_some_and(|s| s.is_dirty()),
        "draft must be dirty after plugin setting edit"
    );
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|e| panic!("cancel settings: {e}"));
    let disk_after_cancel = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(!disk_after_cancel.contains("pluginSettings"));

    // Reopen, edit bool + enum + int, then Apply -> persists cleanly.
    open_prefs_settings_tab(&mut session, idx);
    for offset in [0, 1, 3] {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_SETTING_EDIT_BASE + offset))
            .unwrap_or_else(|e| panic!("edit {offset}: {e}"));
    }
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
        .unwrap_or_else(|e| panic!("apply settings: {e}"));
    assert_rehydrated_prefs(&session, &settings_path, idx);

    // Reset all settings, click OK, and verify disk clears pluginSettings cleanly.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_SETTING_RESET_ALL))
        .unwrap_or_else(|e| panic!("reset all: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::OK))
        .unwrap_or_else(|e| panic!("ok settings: {e}"));
    let disk_reset = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(PluginSettingsValues::hydrate_from_jsonc(&disk_reset).is_empty());

    // Disabling the plugin hides the Settings tab immediately.
    open_prefs_settings_tab(&mut session, idx);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_TOGGLE_SELECTED))
        .unwrap_or_else(|e| panic!("disable: {e}"));
    assert!(!has_slot(&session, settings_tab_btn), "Settings tab must hide when disabled");
}

#[test]
fn plugin_string_setting_accepts_keyboard_input_and_persists_on_apply() {
    use kpui::platform::PlatformEvent;
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::messages::settings_h3::settings_draft;

    let root = TempDir::new("string-e2e");
    let user_plugins = root.0.join("user-plugins");
    write_prefs_ext(&user_plugins);
    let settings_path = root.0.join("settings.jsonc");
    fs::write(&settings_path, "{\n  \"plugins.autoActivate\": true\n}\n")
        .unwrap_or_else(|e| panic!("write settings: {e}"));

    let mut controller = crate::workbench_app::controller::KodeWorkbench::new(&root.0)
        .unwrap_or_else(|e| panic!("controller: {e}"));
    controller.plugin_service = PluginService::with_dirs(
        Some(user_plugins),
        None,
        &PluginConfigState::default(),
        false,
    );
    let idx = controller
        .plugin_snapshot()
        .descriptors
        .iter()
        .position(|d| d.manifest.id.as_str() == PREFS_PLUGIN_ID)
        .unwrap_or_else(|| panic!("prefs-ext missing"));
    let endpoint_field = super::super::pages_plugins::settings_tab::flatten_plugin_fields(
        &controller.plugin_snapshot().descriptors[idx],
    )[2]
    .clone();

    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(controller)),
        WindowId::INVALID,
    );
    state.shell.settings = SettingsState::load_from_startup_path(&settings_path);
    settings_draft::open(&mut state);
    assert!(settings_draft::try_reduce_action(
        &mut state,
        plugin_actions::PLUGIN_SELECT_BASE + idx as u64,
    )
    .is_some());
    assert!(settings_draft::try_reduce_action(
        &mut state,
        plugin_actions::PLUGIN_TAB_SETTINGS,
    )
    .is_some());
    assert!(settings_draft::try_reduce_action(
        &mut state,
        plugin_actions::PLUGIN_SETTING_EDIT_BASE + 2,
    )
    .is_some());
    assert!(plugin_actions::is_plugin_setting_editing(
        &state.shell.settings,
        PREFS_PLUGIN_ID,
        "endpoint",
    ));
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x41,
            pressed: true,
            modifiers: 0x02,
        },
    ));
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "https://saved.example".to_owned(),
            from_ime: false,
        },
    ));
    assert!(settings_draft::try_reduce_action(&mut state, actions::APPLY).is_some());
    let disk = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    let vals = PluginSettingsValues::hydrate_from_jsonc(&disk);
    assert_eq!(
        vals.resolve(PREFS_PLUGIN_ID, &endpoint_field),
        PluginSettingValue::String("https://saved.example".into())
    );
}
