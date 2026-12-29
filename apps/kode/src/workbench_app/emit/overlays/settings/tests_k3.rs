// @author kongweiguang
#![deny(unsafe_code)]

//! K3 regression tests: aligned Settings sidebar slots, dropdown lifecycle, UI zoom & UI font size.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, WindowId};

use super::dropdown::SettingsDropdownId;
use super::schema::{CATEGORY_KEYS, SettingsPageId};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::impact::{ImpactSnapshot, classify_message_impact};
use crate::workbench_app::messages::settings_h3::{SettingsH3Action, settings_draft as actions};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("kode-k3-{tag}-{}-{id}", std::process::id()));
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

fn session_with(
    dir: &TempDir,
    initial_jsonc: &str,
) -> (PathBuf, crate::fixture::WorkbenchSession<HeadlessHost>) {
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, initial_jsonc).unwrap_or_else(|e| panic!("write: {e}"));
    let settings = SettingsState::load_from_startup_path(&settings_path);
    let session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    (settings_path, session)
}

#[test]
fn all_top_level_sidebar_categories_reserve_fixed_16px_leading_chevron_slot() {
    let dir = TempDir::new("sidebar-align");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));

    let sidebar = NodeKey::from_str("kode/settings/card").child(2).child(1);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);

    for idx in 0..CATEGORY_KEYS.len() {
        let row = sidebar.child(200 + idx as u64);
        let leading = row.child(1);
        let slot = slots
            .iter()
            .find(|s| s.key == leading)
            .unwrap_or_else(|| panic!("category {idx} missing fixed 16px leading chevron slot"));
        let entry = session
            .runtime
            .style_table()
            .get(slot.style)
            .unwrap_or_else(|e| panic!("style lookup: {e}"));
        assert_eq!(
            entry.layout().width(),
            kpui::style::Sizing::Fixed(Px(16.0)),
            "category {idx} leading slot must be fixed 16px wide"
        );
        let is_branch = idx == 2;
        assert_eq!(
            slot.binding != Slot::NONE_INDEX,
            is_branch,
            "only multi-page branch category should bind chevron toggle"
        );
    }

    let child_indent = sidebar
        .child(300 + SettingsPageId::EditorGeneral as u64)
        .child(1);
    let indent_slot = slots
        .iter()
        .find(|s| s.key == child_indent)
        .unwrap_or_else(|| panic!("child page missing uniform 24px indent box"));
    let indent_entry = session
        .runtime
        .style_table()
        .get(indent_slot.style)
        .unwrap_or_else(|e| panic!("style lookup: {e}"));
    assert_eq!(
        indent_entry.layout().width(),
        kpui::style::Sizing::Fixed(Px(24.0)),
        "child page indent must be fixed 24px wide"
    );
}

#[test]
fn dropdown_open_select_escape_outside_click_and_overlay_region_mask() {
    let _typo_guard = crate::workbench_app::typography::test_lock();
    let dir = TempDir::new("dropdown");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));

    let open_msg =
        WorkbenchMsg::SettingsH3(actions::TOGGLE_DROPDOWN | SettingsDropdownId::UiZoom as u64);
    let before =
        ImpactSnapshot::capture(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0);
    session
        .dispatch_message(open_msg.clone())
        .unwrap_or_else(|e| panic!("open dropdown: {e}"));
    let after =
        ImpactSnapshot::capture(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0);
    assert_eq!(
        classify_message_impact(&open_msg, &before, &after),
        RegionMask::OVERLAY,
        "opening dropdown must only dirty OVERLAY"
    );
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .settings
            .open_dropdown,
        Some(SettingsDropdownId::UiZoom)
    );
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        slots
            .iter()
            .any(|s| s.key == NodeKey::from_str("kode/settings/dropdown_menu")),
        "open dropdown must emit floating popup card"
    );
    assert!(
        slots
            .iter()
            .any(|s| s.key == NodeKey::from_str("kode/settings/dropdown_scrim")),
        "open dropdown must emit click-outside scrim"
    );

    // Outside click closes dropdown without closing Settings modal.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CLOSE_DROPDOWN))
        .unwrap_or_else(|e| panic!("close dropdown: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert!(st.0.shell.settings_open);
        assert_eq!(st.0.shell.settings.open_dropdown, None);
    }

    assert_esc_and_page_switch_close_dropdown(&mut session);
}

fn assert_esc_and_page_switch_close_dropdown(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
) {
    // Esc closes open dropdown first and leaves Settings open.
    let mut esc_state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    esc_state.shell.settings.open_dropdown = Some(SettingsDropdownId::UiZoom);
    let esc = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x1B,
        pressed: true,
        modifiers: 0,
    };
    let handled = crate::workbench_app::input::handle_platform_event(&mut esc_state, &esc);
    assert!(handled, "Esc must be consumed by open dropdown");
    assert!(
        esc_state.shell.settings_open,
        "Esc must close dropdown before Settings"
    );
    assert_eq!(esc_state.shell.settings.open_dropdown, None);

    // Page navigation clears any open dropdown.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::TOGGLE_DROPDOWN | SettingsDropdownId::UiLanguage as u64,
        ))
        .unwrap_or_else(|e| panic!("open lang dropdown: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::EditorGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("switch page: {e}"));
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .settings
            .open_dropdown,
        None
    );
}

#[test]
fn ui_zoom_and_ui_font_size_persist_and_wire_to_runtime_zoom() {
    let dir = TempDir::new("zoom-uifont");
    let (settings_path, mut session) = session_with(&dir, "{}\n");
    assert!((session.runtime.user_zoom() - 1.0).abs() < 1e-6);

    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));

    // Index 4 -> 125% UI zoom; index 3 -> 15px UI font size.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetUiZoom(4).encode(),
        ))
        .unwrap_or_else(|e| panic!("set zoom: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetUiFontSize(3).encode(),
        ))
        .unwrap_or_else(|e| panic!("set ui font: {e}"));

    // Draft edits do not change live runtime zoom until Apply/OK.
    assert!((session.runtime.user_zoom() - 1.0).abs() < 1e-6);

    let before =
        ImpactSnapshot::capture(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0);
    let apply_msg = WorkbenchMsg::SettingsH3(actions::APPLY);
    session
        .dispatch_message(apply_msg.clone())
        .unwrap_or_else(|e| panic!("apply: {e}"));
    let after =
        ImpactSnapshot::capture(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0);
    assert_eq!(
        classify_message_impact(&apply_msg, &before, &after),
        RegionMask::ALL,
        "applying UI Zoom / UI Font Size must invalidate ALL regions"
    );
    assert!(
        (session.runtime.user_zoom() - 1.25).abs() < 1e-6,
        "expected runtime user_zoom 1.25, got {}",
        session.runtime.user_zoom()
    );
    assert_eq!(after.ui_scale_pct, 125);
    assert_eq!(after.ui_font_size, 15);

    // Reload from JSONC and verify startup wires set_user_zoom immediately.
    let reloaded = SettingsState::load_from_startup_path(&settings_path);
    assert_eq!(reloaded.v5.ui_scale_pct, 125);
    assert_eq!(reloaded.v5.ui_font_size, 15);
    let reloaded_session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        reloaded,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("reload runtime: {e}"));
    assert!((reloaded_session.runtime.user_zoom() - 1.25).abs() < 1e-6);
}
