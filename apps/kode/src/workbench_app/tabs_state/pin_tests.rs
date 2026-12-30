// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 39 regression tests for pinned-tab left grouping, pin icon emission, and close guards.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::services::ViewId;
use kpui::platform::{MockPlatformHost, PlatformHost, WindowConfig};
use kpui::prelude::{NodeKey, Px, SemanticRole, Size};

use super::TabShellState;
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::emit::editor::tab_menu::TabContextMenuAction;
use crate::workbench_app::emit::editor::tabs::{TAB_RAIL_TOGGLE_PIN_TAG, pack_tab_rail_action};
use crate::workbench_app::messages::search_quick_open::reduce_tab_context_action;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::UiTheme;

static NEXT_PIN_WS: AtomicU64 = AtomicU64::new(1);

fn temp_ws(tag: &str) -> std::path::PathBuf {
    let seq = NEXT_PIN_WS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w39-pin-{tag}-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    for name in ["a.rs", "b.rs", "c.rs", "d.rs"] {
        std::fs::write(dir.join(name), format!("pub fn {}() {{}}\n", &name[..1]))
            .unwrap_or_else(|e| panic!("write {name}: {e}"));
    }
    dir
}

fn open_four_state(root: &Path) -> (WorkbenchState, Vec<ViewId>) {
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(root)
        .unwrap_or_else(|e| panic!("wb: {e}"));
    let mut views = Vec::new();
    for name in ["a.rs", "b.rs", "c.rs", "d.rs"] {
        views.push(
            wb.open_file(name)
                .unwrap_or_else(|e| panic!("open {name}: {e}"))
                .view_id(),
        );
    }
    let mut platform = MockPlatformHost::new();
    let window_id = platform
        .create_window(WindowConfig::new("w39-pin", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("{e}"));
    let state = WorkbenchState::new(std::rc::Rc::new(std::cell::RefCell::new(wb)), window_id);
    (state, views)
}

fn run_action(state: &mut WorkbenchState, target: ViewId, path: &str, action: TabContextMenuAction) {
    state
        .shell
        .w6
        .tab_menu
        .open_at(target, EditorGroupId::Primary, path, Some((160.0, 52.0)));
    reduce_tab_context_action(state, action).unwrap_or_else(|e| panic!("{action:?}: {e}"));
}

#[test]
fn pin_moves_to_left_prefix_unpin_moves_after_prefix_and_drag_respects_boundary() {
    let mut tabs_ui = TabShellState::default();
    let live = [10, 20, 30, 40];
    let sig_initial = tabs_ui.pinning_signature();

    // Pin 30 -> moves to start of tab rail (end of 0-length pinned prefix).
    assert!(tabs_ui.toggle_pin_in_order(30, &live));
    assert_eq!(tabs_ui.visual_tab_order(&live), vec![30, 10, 20, 40]);
    assert_ne!(tabs_ui.pinning_signature(), sig_initial);

    // Pin 40 -> moves to end of pinned prefix ([30*, 40*, 10, 20]).
    let sig_one = tabs_ui.pinning_signature();
    assert!(tabs_ui.toggle_pin_in_order(40, &live));
    assert_eq!(tabs_ui.visual_tab_order(&live), vec![30, 40, 10, 20]);
    assert_ne!(tabs_ui.pinning_signature(), sig_one);

    // Dragging pinned 30 onto unpinned 20 clamps inside pinned prefix ([40*, 30*, 10, 20]).
    assert!(tabs_ui.reorder_tab(30, 20, &live));
    assert_eq!(tabs_ui.visual_tab_order(&live), vec![40, 30, 10, 20]);

    // Dragging unpinned 20 onto pinned 40 clamps to first unpinned slot ([40*, 30*, 20, 10]).
    assert!(tabs_ui.reorder_tab(20, 40, &live));
    assert_eq!(tabs_ui.visual_tab_order(&live), vec![40, 30, 20, 10]);

    // Unpinning 40 places it immediately after the remaining pinned tab 30 ([30*, 40, 20, 10]).
    assert!(!tabs_ui.toggle_pin_in_order(40, &live));
    assert_eq!(tabs_ui.visual_tab_order(&live), vec![30, 40, 20, 10]);
}

#[test]
fn close_others_saved_right_and_left_skip_pinned_while_explicit_close_and_all_remove_them() {
    let root = temp_ws("guards");
    let (mut state, views) = open_four_state(&root);
    let (a, b, c, d) = (views[0], views[1], views[2], views[3]);

    // Pin `c` -> pinned tab `c*` moves to index 0 ahead of every unpinned tab.
    run_action(&mut state, c, "c.rs", TabContextMenuAction::TogglePin);
    assert!(state.shell.w6.tabs_ui.is_pinned(c.raw()));
    let live: Vec<u64> = state.controller.borrow().live_tab_view_ids();
    let ordered = state.shell.w6.tabs_ui.visual_tab_order(&live);
    assert_eq!(ordered[0], c.raw(), "pinned tab must lead visual order");
    let pos_a = ordered.iter().position(|&id| id == a.raw()).unwrap_or(0);
    let pos_b = ordered.iter().position(|&id| id == b.raw()).unwrap_or(0);
    let pos_d = ordered.iter().position(|&id| id == d.raw()).unwrap_or(0);
    assert!(0 < pos_a && pos_a < pos_b && pos_b < pos_d, "order={ordered:?}");

    // Close to Left of `b` closes `a` (and any startup tab left of `b`) while preserving pinned `c*`, `b`, `d`.
    run_action(&mut state, b, "b.rs", TabContextMenuAction::CloseToLeft);
    let after_left = state.controller.borrow().live_tab_view_ids();
    assert!(after_left.contains(&c.raw()) && after_left.contains(&b.raw()) && after_left.contains(&d.raw()));
    assert!(!after_left.contains(&a.raw()));

    // Dirty `d`; CloseSaved skips both pinned `c*` and dirty `d`, closing clean unpinned `b`.
    {
        let mut ctrl = state.controller.borrow_mut();
        ctrl.activate_view(d).unwrap_or_else(|e| panic!("{e}"));
        ctrl.insert_text_at_cursor("// dirty\n").unwrap_or_else(|e| panic!("{e}"));
    }
    run_action(&mut state, d, "d.rs", TabContextMenuAction::CloseSaved);
    let after_saved = state.controller.borrow().live_tab_view_ids();
    assert!(after_saved.contains(&c.raw()) && after_saved.contains(&d.raw()));
    assert!(!after_saved.contains(&b.raw()));

    // Reopen `a.rs` clean; CloseOthers on `a` preserves pinned `c*` and target `a` (closes clean? `d` is dirty so prompt may keep `d`).
    let a2 = state.controller.borrow_mut().open_file("a.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
    let b2 = state.controller.borrow_mut().open_file("b.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
    let _ = b2;
    run_action(&mut state, a2, "a.rs", TabContextMenuAction::CloseOthers);
    let after_others = state.controller.borrow().live_tab_view_ids();
    assert!(after_others.contains(&c.raw()), "CloseOthers must preserve pinned tab c*");
    assert!(after_others.contains(&a2.raw()), "CloseOthers must keep target tab a");
    assert!(!after_others.contains(&b2.raw()), "CloseOthers must close unpinned clean b");

    // CloseToRight on pinned `c*` closes unpinned `a2` while preserving pinned `c*`.
    run_action(&mut state, c, "c.rs", TabContextMenuAction::CloseToRight);
    let after_right = state.controller.borrow().live_tab_view_ids();
    assert!(after_right.contains(&c.raw()), "CloseToRight must preserve pinned tab c*");
    assert!(!after_right.contains(&a2.raw()), "CloseToRight must close unpinned tab a");

    // Explicit Close on pinned `c*` closes it cleanly.
    run_action(&mut state, c, "c.rs", TabContextMenuAction::Close);
    assert!(!state.controller.borrow().live_tab_view_ids().contains(&c.raw()));

    // CloseAll closes clean pinned tabs too.
    let e = state.controller.borrow_mut().open_file("b.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
    run_action(&mut state, e, "b.rs", TabContextMenuAction::TogglePin);
    assert!(state.shell.w6.tabs_ui.is_pinned(e.raw()));
    run_action(&mut state, e, "b.rs", TabContextMenuAction::CloseAll);
    assert!(!state.controller.borrow().live_tab_view_ids().contains(&e.raw()));

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pinned_tab_emits_pin_icon_in_dark_and_light_themes_and_clicking_unpins() {
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let root = temp_ws(match theme { UiTheme::Dark => "dark", UiTheme::Light => "light" });
        let viewport = Size::new(Px(1280.0), Px(820.0));
        let mut platform = MockPlatformHost::new();
        let window_id = platform
            .create_window(WindowConfig::new("pin-icon", viewport))
            .unwrap_or_else(|e| panic!("{e}"));
        let settings = SettingsState { theme, ..SettingsState::default() };
        let mut session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            settings,
            kpui::prelude::HeadlessHost::new(viewport),
            &root,
            window_id,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let view_a = session.controller.borrow_mut().open_file("a.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
        let view_b = session.controller.borrow_mut().open_file("b.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
        session.dispatch_message(WorkbenchMsg::OpenTabMenu(view_b)).unwrap_or_else(|e| panic!("{e}"));
        session
            .dispatch_message(WorkbenchMsg::TabContextAction(TabContextMenuAction::TogglePin.raw()))
            .unwrap_or_else(|e| panic!("{e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));

        let rail_key = NodeKey::from_str("kode/editor/tabbar").child(1);
        let pinned_slot_key = rail_key.child(view_b.raw()).child(5);
        let unpinned_slot_key = rail_key.child(view_a.raw()).child(5);
        let kernel = session.runtime.kernel();
        let slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or(&[]);
        let (pin_idx, _) = slots
            .iter()
            .enumerate()
            .find(|(_, s)| s.key == pinned_slot_key)
            .unwrap_or_else(|| panic!("missing pinned right slot in {theme:?}"));
        let (close_idx, _) = slots
            .iter()
            .enumerate()
            .find(|(_, s)| s.key == unpinned_slot_key)
            .unwrap_or_else(|| panic!("missing unpinned right slot in {theme:?}"));
        let pin_a11y = kernel.committed_a11y(session.scopes.editor, pin_idx as u32);
        let close_a11y = kernel.committed_a11y(session.scopes.editor, close_idx as u32);
        assert!(matches!(pin_a11y, Some((SemanticRole::Button, label)) if label.contains("b.rs")));
        assert!(matches!(close_a11y, Some((SemanticRole::Button, label)) if label.contains("a.rs")));
        assert_ne!(pin_a11y, close_a11y);

        // Verify pinned tab actually sits before unpinned tab in committed slot order.
        let pos_b = slots.iter().position(|s| s.key == rail_key.child(view_b.raw())).unwrap_or(usize::MAX);
        let pos_a = slots.iter().position(|s| s.key == rail_key.child(view_a.raw())).unwrap_or(0);
        assert!(pos_b < pos_a, "pinned tab must render to the left of unpinned tabs in {theme:?}");

        // Clicking the pin icon unpins `b.rs` cleanly.
        session
            .dispatch_message(WorkbenchMsg::TabRailAction(pack_tab_rail_action(
                TAB_RAIL_TOGGLE_PIN_TAG,
                view_b.raw(),
            )))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.w6.tabs_ui.is_pinned(view_b.raw()));

        drop(session);
        let _ = std::fs::remove_dir_all(&root);
    }
}
