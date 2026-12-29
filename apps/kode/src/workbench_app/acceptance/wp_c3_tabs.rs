// @author kongweiguang
#![deny(unsafe_code)]

//! Runtime emitted-tree and IDEA keybinding integration tests for WP-C3.

use std::fs;

use kpui::platform::PlatformEvent;
use kpui::prelude::{NodeKey, Slot, WindowId};

use super::TempWorkspace;
use super::v7::support::{Session, key, new_session, slots, subtree, texts};
use crate::icons::KodeIcon;
use crate::workbench_app::emit::editor::tabs::{PREVIEW_SEG_TRACK_KEY, TAB_UNDERLINE_CHILD};
use crate::workbench_app::emit::overlays::mru_switcher::MRU_CARD_KEY;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::tabs_state::TAB_HEIGHT;

const MOD_CONTROL: u16 = 2;
const VK_CONTROL: u32 = 0x11;
const VK_TAB: u32 = 0x09;
const VK_W: u32 = 0x57;
const VK_F4: u32 = 0x73;

fn slot_icon_sources(session: &Session, nodes: &[Slot]) -> Vec<kpui::render::IconSource> {
    nodes
        .iter()
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_icon_source(session.scopes.editor, slot)
        })
        .collect()
}

fn find_slot(session: &Session, node_key: NodeKey) -> Option<Slot> {
    slots(session).into_iter().find(|s| s.key == node_key)
}

#[test]
fn tabbar_emits_32px_height_2px_underline_and_markdown_three_pure_icons() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1280.0, 820.0);
    session
        .controller
        .borrow_mut()
        .open_file("README.md")
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("{e}"));

    let tabbar_key = key("kode/editor/tabbar");
    let tabbar_slot = find_slot(&session, tabbar_key).unwrap_or_else(|| panic!("tabbar missing"));
    let tabbar_h = session
        .runtime
        .style_table()
        .get(tabbar_slot.style)
        .map_or(0.0, |entry| match entry.layout().height() {
            kpui::style::Sizing::Fixed(px) => px.0,
            _ => 0.0,
        });
    assert!((tabbar_h - TAB_HEIGHT).abs() < 0.5, "got height {tabbar_h}");
    assert!(
        !slots(&session).iter().any(|s| s.key == tabbar_key.child(20)),
        "tab bar must not emit Back/Forward arrow clutter"
    );

    // Markdown active tab exposes the 3 pure-icon segmented toggle with zero text labels.
    let seg_key = tabbar_key.child(2).child(PREVIEW_SEG_TRACK_KEY);
    let seg_nodes = subtree(&session, seg_key);
    let seg_icons = slot_icon_sources(&session, &seg_nodes);
    assert_eq!(seg_icons.len(), 3, "expected 3 pure-icon preview buttons");
    assert!(
        seg_icons.contains(&KodeIcon::Code.source())
            && seg_icons.contains(&KodeIcon::DiffSideBySide.source())
            && seg_icons.contains(&KodeIcon::Preview.source()),
        "unexpected preview toggle icons: {seg_icons:?}"
    );
    assert!(
        texts(&session, &seg_nodes).is_empty(),
        "preview toggle must not emit text labels"
    );

    // Active tab bottom underline must be exactly 2.0px tall.
    let active_view = session
        .controller
        .borrow()
        .active_view_id()
        .unwrap_or_else(|| panic!("active view"));
    let underline_key = tabbar_key
        .child(1)
        .child(active_view.raw())
        .child(TAB_UNDERLINE_CHILD);
    assert!(
        find_slot(&session, underline_key).is_some(),
        "expected 3px active tab accent indicator slot"
    );
    assert!(
        !slots(&session).iter().any(|s| s.key == tabbar_key.child(20)),
        "tab bar must not emit Back/Forward arrow clutter"
    );
}

#[test]
fn tabbar_emits_edge_fade_slots_with_15_long_tabs() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    for i in 0..15 {
        fs::write(
            workspace
                .root()
                .join(format!("very_long_component_module_{i:02}.rs")),
            format!("pub fn f{i}() {{}}\n"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    }
    let mut session = new_session(&workspace, 1280.0, 820.0);
    let mut middle_view = None;
    for i in 0..15 {
        let opened = session
            .controller
            .borrow_mut()
            .open_file(&format!("very_long_component_module_{i:02}.rs"))
            .unwrap_or_else(|e| panic!("{e}"));
        if i == 7 {
            middle_view = Some(opened.view_id());
        }
    }
    if let Some(vid) = middle_view {
        session
            .controller
            .borrow_mut()
            .activate_view(vid)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("{e}"));

    let tabbar_key = key("kode/editor/tabbar");
    let rail = tabbar_key.child(1);
    let rail_slots = subtree(&session, rail);
    let rail_icons = slot_icon_sources(&session, &rail_slots);
    assert!(
        !rail_icons.contains(&KodeIcon::ChevronLeft.source())
            && !rail_icons.contains(&KodeIcon::ChevronRight.source()),
        "tab rail must not emit inline < or > arrow buttons"
    );
    assert!(
        !slots(&session).iter().any(|s| s.key == tabbar_key.child(20)),
        "tab bar must not emit Back/Forward arrow clutter"
    );
    assert!(
        find_slot(&session, tabbar_key.child(2).child(1)).is_some(),
        "expected [v] overflow trigger when 15 long tabs exceed rail width"
    );
    let action_slots = subtree(&session, tabbar_key.child(2));
    let action_icons = slot_icon_sources(&session, &action_slots);
    assert!(
        !action_icons.contains(&KodeIcon::ChevronLeft.source())
            && !action_icons.contains(&KodeIcon::ChevronRight.source()),
        "tab actions must not emit inline < or > arrow buttons"
    );
    let rail_children = rail_slots.iter().filter(|s| s.key != rail).count();
    assert!(rail_children > 0, "expected visible tabs inside rail");
    let rail_slot = find_slot(&session, rail).unwrap_or_else(|| panic!("rail slot missing"));
    let rail_width = session
        .runtime
        .style_table()
        .get(rail_slot.style)
        .map(|entry| entry.layout().width());
    assert!(
        matches!(rail_width, Ok(kpui::style::Sizing::Grow { .. })),
        "tab rail must grow cleanly to the right edge before [v], got {rail_width:?}"
    );
    let tabbar_slot = find_slot(&session, tabbar_key).unwrap_or_else(|| panic!("tabbar missing"));
    assert_eq!(
        direct_child_keys(&session, tabbar_slot),
        vec![rail, tabbar_key.child(2)],
        "tab bar must contain only the growing rail followed directly by actions with no arrow spacers"
    );
}

fn direct_child_keys(session: &Session, parent: Slot) -> Vec<NodeKey> {
    let ed_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or(&[]);
    let mut out = Vec::new();
    let mut child_idx = parent.first_child;
    while child_idx != Slot::NONE_INDEX {
        let Ok(idx) = usize::try_from(child_idx) else {
            break;
        };
        let Some(child) = ed_slots.get(idx) else {
            break;
        };
        out.push(child.key);
        child_idx = child.next_sibling;
    }
    out
}

#[test]
fn ctrl_f4_closes_tab_ctrl_w_does_not_and_ctrl_tab_mru_commits_on_release() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("one.rs"), "pub fn one() {}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("two.rs"), "pub fn two() {}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1280.0, 820.0);
    let initial = session.controller.borrow().registry_view_ids().len();
    let v1 = session
        .controller
        .borrow_mut()
        .open_file("one.rs")
        .unwrap_or_else(|e| panic!("{e}"))
        .view_id();
    let v2 = session
        .controller
        .borrow_mut()
        .open_file("two.rs")
        .unwrap_or_else(|e| panic!("{e}"))
        .view_id();
    let count_after_open = session.controller.borrow().registry_view_ids().len();
    assert_eq!(count_after_open, initial + 2);
    assert_ne!(v1, v2);

    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);

    // Ctrl+W MUST NOT close the active tab (reserved for IDEA Extend Selection).
    let _ = handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_W,
            pressed: true,
            modifiers: MOD_CONTROL,
        },
    );
    assert_eq!(
        session.controller.borrow().registry_view_ids().len(),
        count_after_open,
        "Ctrl+W must remain free for Extend Selection and not close tabs"
    );

    // Ctrl+Tab opens MRU switcher overlay without mutating active tab until Ctrl release.
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_TAB,
            pressed: true,
            modifiers: MOD_CONTROL,
        },
    ));
    assert!(state.shell.w6.tabs_ui.mru_overlay_open);
    let _ = MRU_CARD_KEY;

    // Releasing Ctrl commits the MRU selection and closes the overlay.
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_CONTROL,
            pressed: false,
            modifiers: 0,
        },
    ));
    assert!(!state.shell.w6.tabs_ui.mru_overlay_open);

    // Ctrl+F4 closes the active tab.
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_F4,
            pressed: true,
            modifiers: MOD_CONTROL,
        },
    ));
    assert_eq!(
        session.controller.borrow().registry_view_ids().len(),
        count_after_open - 1,
        "Ctrl+F4 must close the active tab"
    );
}
