// @author kongweiguang
#![deny(unsafe_code)]

//! B3 regression tests for expanded menu switching, non-blocking backdrop, row wiring,
//! and caption control DPI geometry.

use kpui::prelude::{HeadlessHost, LocalNodeKey, NodeKey, Px, Size, Slot, SlotFlags, WindowId};
use kpui::types::NodeEventKind;

use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::emit::topbar_menu::items::menu_items;
use crate::workbench_app::messages::{Command, WorkbenchMsg};
use crate::workbench_app::shell_state::{PopupKind, SettingsState, TopLevelMenu};

fn session() -> crate::fixture::WorkbenchSession<HeadlessHost> {
    create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        env!("CARGO_MANIFEST_DIR"),
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime init failed: {error}"))
}

#[test]
fn expanded_menu_backdrop_starts_below_topbar_so_headers_stay_clickable() {
    let mut session = session();
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Menu))
        .unwrap_or_else(|error| panic!("open menu: {error}"));
    let scrim = NodeKey::from_str("kode/topbar/menu-bar/scrim");
    let over = session
        .runtime
        .kernel()
        .committed_layout_override(session.scopes.overlay, LocalNodeKey::semantic(scrim))
        .unwrap_or_else(|| panic!("missing menu backdrop override"));
    assert!(over.is_overlay());
    assert!(over.offset_y_px() >= 39.5 && over.offset_y_px() <= 40.5);
    assert!((over.height_px() - 780.0).abs() <= 1.0);
}

#[test]
fn expanded_bar_header_activation_switches_menus_without_closing() {
    let mut session = session();
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Menu))
        .unwrap_or_else(|error| panic!("open menu: {error}"));
    for menu in TopLevelMenu::ALL {
        let key = NodeKey::from_str("kode/topbar/menu-bar").child(u64::from(menu.index()));
        let index = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.topbar)
            .unwrap()
            .iter()
            .position(|slot| slot.key == key && slot.binding != Slot::NONE_INDEX)
            .unwrap_or_else(|| panic!("missing clickable header {menu:?}"));
        session
            .activate_in(session.scopes.topbar, index)
            .unwrap_or_else(|error| panic!("activate {menu:?}: {error}"));
        let state = session.runtime.state().unwrap();
        assert!(
            state.0.shell.menu_bar.expanded,
            "menu closed after {menu:?}"
        );
        assert_eq!(state.0.shell.menu_bar.active_menu_index, menu.index());
        assert_eq!(state.0.shell.open_popup, Some(PopupKind::Menu));
    }
}

#[test]
fn expanded_bar_headers_bind_pointer_enter_for_hover_switching() {
    let mut session = session();
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Menu))
        .unwrap_or_else(|error| panic!("open menu: {error}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.topbar)
        .unwrap();
    for menu in TopLevelMenu::ALL {
        let key = NodeKey::from_str("kode/topbar/menu-bar").child(u64::from(menu.index()));
        let index = slots.iter().position(|slot| slot.key == key).unwrap();
        assert!(
            session
                .runtime
                .kernel()
                .committed_node_event(
                    session.scopes.topbar,
                    index as u32,
                    NodeEventKind::PointerEnter
                )
                .is_some(),
            "missing hover switch binding for {menu:?}"
        );
    }
}

#[test]
fn every_rendered_menu_row_is_wired_or_explicitly_disabled() {
    let mut session = session();
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Menu))
        .unwrap_or_else(|error| panic!("open menu: {error}"));
    for menu in TopLevelMenu::ALL {
        session
            .dispatch_message(WorkbenchMsg::TopMenuAction(
                crate::workbench_app::shell_state::MenuBarAction::SelectTopLevel(menu.index())
                    .raw(),
            ))
            .unwrap_or_else(|error| panic!("select {menu:?}: {error}"));
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap();
        for (index, entry) in menu_items(menu).iter().enumerate() {
            assert!(!matches!(
                entry.action,
                crate::workbench_app::emit::topbar_menu::items::MenuItemAction::Command(
                    Command::Noop
                )
            ));
            let key = NodeKey::from_str("kode/popup/menu").child(200 + index as u64 * 2);
            let slot = slots
                .iter()
                .find(|slot| slot.key == key)
                .unwrap_or_else(|| panic!("missing row {menu:?}[{index}]"));
            let wired = slot.binding != Slot::NONE_INDEX;
            let disabled = slot.flags & SlotFlags::DISABLED != 0;
            assert!(wired || disabled, "dead menu row {menu:?}[{index}]");
        }
    }
}
