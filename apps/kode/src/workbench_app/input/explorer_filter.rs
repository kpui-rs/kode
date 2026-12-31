// @author kongweiguang
#![deny(unsafe_code)]

//! Live keyboard/text capture for the inline Explorer file filter input bar (`FT-09`).

use kpui::platform::PlatformEvent;

use super::{MOD_ALT, MOD_CONTROL, MOD_META, VK_BACK, VK_ESCAPE, VK_RETURN, WorkbenchState};
use crate::workbench_app::shell_state::PanelId;

/// Intercepts typing, Backspace, Enter, and Escape while the inline Explorer filter is focused.
///
/// Returns `None` when the filter is inactive or when a modifier shortcut (e.g. `Ctrl+B`) should
/// continue through normal workbench key routing.
pub(super) fn try_handle_explorer_filter_event(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> Option<bool> {
    if !state.shell.w6.explorer_filter_open
        || !state.shell.w6.explorer_filter_focused
        || !state.shell.is_active(PanelId::Project)
        || state.shell.open_popup.is_some()
        || state.shell.w6.quick_open.open
        || state.shell.w6.explorer_rename_prompt.is_some()
        || state.shell.w6.explorer_trash_confirm.is_some()
    {
        return None;
    }
    let _ = super::explorer_view::reconcile(state);
    let result = match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            modifiers,
            ..
        } => {
            let has_chord = (modifiers & (MOD_CONTROL | MOD_ALT | MOD_META)) != 0;
            if has_chord {
                return None;
            }
            match *virtual_key {
                VK_ESCAPE => {
                    state.shell.w6.close_explorer_filter();
                    state.shell.w6.explorer_tree_focused = true;
                    if let Ok(mut c) = state.controller.try_borrow_mut() {
                        let _ = c.explorer_speed_search_clear();
                    }
                    Some(true)
                }
                VK_RETURN => {
                    state.shell.w6.explorer_filter_focused = false;
                    state.shell.w6.explorer_tree_focused = true;
                    Some(true)
                }
                VK_BACK => {
                    let changed = state.shell.w6.explorer_filter_query.pop().is_some();
                    if changed {
                        let q = state.shell.w6.explorer_filter_query.clone();
                        if let Ok(mut c) = state.controller.try_borrow_mut() {
                            c.explorer_reveal_filter_matches(&q);
                        }
                    }
                    Some(changed)
                }
                _ => None,
            }
        }
        PlatformEvent::TextInput { text, .. } => {
            let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if clean.is_empty() {
                return None;
            }
            state.shell.w6.explorer_filter_query.push_str(&clean);
            let q = state.shell.w6.explorer_filter_query.clone();
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                c.explorer_reveal_filter_matches(&q);
            }
            Some(true)
        }
        _ => None,
    };
    let _ = super::explorer_view::reconcile(state);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kpui::types::WindowId;

    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::emit::editor::tabs::{
        TAB_RAIL_DRAG_BEGIN_TAG, TAB_RAIL_DRAG_END, TAB_RAIL_DRAG_OVER_TAG, TAB_RAIL_SCROLL_RIGHT,
        pack_tab_rail_action,
    };
    use crate::workbench_app::messages::explorer_drag::{
        encode_drag_begin, encode_drag_drop, encode_filter_clear, encode_filter_close,
        encode_filter_toggle,
    };
    use crate::workbench_app::messages::{WorkbenchMsg, reduce_workbench};
    use kpui::prelude::{Tx, ValueState};

    fn scratch_ws(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-p73a-tt-{label}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a")).unwrap_or_else(|e| panic!("{e}"));
        fs::create_dir_all(dir.join("b")).unwrap_or_else(|e| panic!("{e}"));
        fs::create_dir_all(dir.join("pkg/nested")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("a/mod.rs"), "pub fn a() {}\n").unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("b/mod.rs"), "pub fn b() {}\n").unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("pkg/lib.rs"), "pub fn p() {}\n").unwrap_or_else(|e| panic!("{e}"));
        dir
    }

    fn dispatch(state: &mut ValueState<WorkbenchState>, msg: WorkbenchMsg) {
        let mut tx = Tx::new();
        reduce_workbench(state, msg, &mut tx).unwrap_or_else(|e| panic!("reduce failed: {e:?}"));
    }

    #[test]
    fn explorer_inline_filter_captures_typing_backspace_clear_escape_and_keeps_parents() {
        let dir = scratch_ws("filter");
        let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
        state.0.shell.activate_panel(PanelId::Project);

        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_filter_toggle()));
        assert!(state.0.shell.w6.explorer_filter_open);
        assert!(state.0.shell.w6.explorer_filter_focused);

        let text_ev = PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "libx".to_owned(),
            from_ime: false,
        };
        assert_eq!(try_handle_explorer_filter_event(&mut state.0, &text_ev), Some(true));
        assert_eq!(state.0.shell.w6.explorer_filter_query, "libx");

        let back_ev = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_BACK,
            pressed: true,
            modifiers: 0,
        };
        assert_eq!(try_handle_explorer_filter_event(&mut state.0, &back_ev), Some(true));
        assert_eq!(state.0.shell.w6.explorer_filter_query, "lib");

        // Ctrl+B must not be swallowed so sidebar toggling still works while filtering.
        let ctrl_b = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: super::super::VK_B,
            pressed: true,
            modifiers: MOD_CONTROL,
        };
        assert_eq!(try_handle_explorer_filter_event(&mut state.0, &ctrl_b), None);

        // First Clear clears query while keeping bar open; second Clear closes it.
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_filter_clear()));
        assert!(state.0.shell.w6.explorer_filter_open);
        assert!(state.0.shell.w6.explorer_filter_query.is_empty());
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_filter_clear()));
        assert!(!state.0.shell.w6.explorer_filter_open);

        // Escape also closes and clears.
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_filter_toggle()));
        let _ = try_handle_explorer_filter_event(&mut state.0, &text_ev);
        let esc_ev = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_ESCAPE,
            pressed: true,
            modifiers: 0,
        };
        assert_eq!(try_handle_explorer_filter_event(&mut state.0, &esc_ev), Some(true));
        assert!(!state.0.shell.w6.explorer_filter_open);
        assert!(state.0.shell.w6.explorer_filter_query.is_empty());
        assert!(
            state.0.shell.w6.explorer_tree_focused,
            "Escape must return focus to the Explorer tree"
        );
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_filter_close()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn explorer_cycle_drop_emits_localized_message_without_debug_leak() {
        let dir = scratch_ws("cycle-msg");
        let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
        let src_id = state.0.paths.borrow_mut().intern("pkg");
        let dst_id = state.0.paths.borrow_mut().intern("pkg/nested");

        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_begin(src_id)));
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_drop(dst_id)));
        let notice = state.0.shell.notice.clone().unwrap_or_default();
        assert!(!notice.is_empty(), "expected cycle rejection notice");
        assert!(
            !notice.contains("CycleIntoSelfOrDescendant"),
            "notice must not leak raw Rust Debug text: {notice}"
        );
        assert!(dir.join("pkg/lib.rs").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tabs_disambiguate_same_names_reorder_scroll_pin_and_close_siblings() {
        let dir = scratch_ws("tabs");
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let _ = wb.open_file("a/mod.rs").unwrap_or_else(|e| panic!("{e}"));
        let _ = wb.open_file("b/mod.rs").unwrap_or_else(|e| panic!("{e}"));
        let _ = wb.open_file("pkg/lib.rs").unwrap_or_else(|e| panic!("{e}"));
        let labels: Vec<String> = wb.view().tabs.into_iter().map(|t| t.label).collect();
        assert!(labels.iter().any(|l| l == "a/mod.rs"), "got {labels:?}");
        assert!(labels.iter().any(|l| l == "b/mod.rs"), "got {labels:?}");

        let ids = wb.live_tab_view_ids();
        assert!(ids.len() >= 3);
        let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));

        // Pin first tab and drag reorder third tab onto first slot.
        state.0.shell.w6.tabs_ui.toggle_pin(ids[0]);
        assert!(state.0.shell.w6.tabs_ui.is_pinned(ids[0]));
        dispatch(
            &mut state,
            WorkbenchMsg::TabRailAction(pack_tab_rail_action(TAB_RAIL_DRAG_BEGIN_TAG, ids[2])),
        );
        dispatch(
            &mut state,
            WorkbenchMsg::TabRailAction(pack_tab_rail_action(TAB_RAIL_DRAG_OVER_TAG, ids[0])),
        );
        dispatch(&mut state, WorkbenchMsg::TabRailAction(TAB_RAIL_DRAG_END));
        assert!(state.0.shell.w6.tabs_ui.dragging_view.is_none());

        // Overflow scroll advances cleanly.
        dispatch(&mut state, WorkbenchMsg::TabRailAction(TAB_RAIL_SCROLL_RIGHT));
        assert!(state.0.shell.w6.tabs_ui.scroll_offset <= ids.len());

        // Close others via tab context menu preserves pinned tabs alongside the target tab.
        let target_vid = kode_core::services::ViewId::new(ids[1]);
        state.0.shell.w6.tab_menu.target_view = Some(target_vid);
        dispatch(
            &mut state,
            WorkbenchMsg::TabContextAction(
                crate::workbench_app::emit::editor::tab_menu::TabContextMenuAction::CloseOthers.raw(),
            ),
        );
        assert_eq!(state.0.controller.borrow().live_tab_view_ids(), vec![ids[0], ids[1]]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_pointer_bridge_routes_text_and_keys_to_explorer_filter_not_editor() {
        let dir = scratch_ws("bridge-filter");
        let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
        let mut bridge = super::super::PointerBridgeState::default();
        state.0.shell.activate_panel(PanelId::Project);
        state.0.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;

        // Opening Filter Files must capture subsequent live TextInput through pointer_bridge
        // instead of leaking keystrokes into the Welcome/Editor document.
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_filter_toggle()));
        let text_ev = PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "alpha".to_owned(),
            from_ime: false,
        };
        let handled = super::super::pointer_bridge::handle_text_with_ime_for_test(
            &mut state.0,
            "alpha",
            false,
        );
        assert!(handled);
        assert_eq!(state.0.shell.w6.explorer_filter_query, "alpha");
        assert!(
            state.0.controller.borrow().active_buffer().is_some_and(|b| !b.is_dirty()),
            "Welcome/Editor buffer must remain clean while typing in Explorer filter"
        );
        let _ = (text_ev, &mut bridge);

        // Escape through the live key router dismisses and clears the filter cleanly.
        let esc_ev = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_ESCAPE,
            pressed: true,
            modifiers: 0,
        };
        assert!(super::super::pointer_bridge::handle_key_event_for_test(
            &mut state.0,
            &mut bridge,
            &esc_ev,
            VK_ESCAPE,
            0,
        ));
        assert!(!state.0.shell.w6.explorer_filter_open);
        assert!(state.0.shell.w6.explorer_filter_query.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dd12_drag_threshold_copy_mode_and_multi_select_tags_work() {
        use crate::workbench_app::messages::explorer_drag::{
            encode_drag_begin, encode_drag_copy_mode, encode_drag_hover, encode_drag_release,
            encode_row_click_ctrl, encode_row_click_shift, poll_drag_tick, update_drag_pointer,
        };
        use kpui::prelude::{Point, Px};

        let dir = scratch_ws("dd12-drag");
        fs::create_dir_all(dir.join("dst")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("orig.rs"), "pub fn x() {}\n").unwrap_or_else(|e| panic!("{e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline && wb.explorer_has_pending() {
            wb.poll_explorer();
            std::thread::yield_now();
        }
        let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
        let orig_id = state.0.paths.borrow_mut().intern("orig.rs");
        let dst_id = state.0.paths.borrow_mut().intern("dst");
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click_ctrl(orig_id)));
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click_shift(dst_id)));
        assert!(!state.0.controller.borrow().explorer_selected_paths().is_empty());

        state.0.shell.w6.last_pointer_pos = Some(Point::new(Px(10.0), Px(10.0)));
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_begin(orig_id)));
        assert!(!update_drag_pointer(&mut state.0, 12.0, 11.0, false));
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_hover(dst_id)));
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_release()));
        assert!(dir.join("orig.rs").is_file());
        assert!(!dir.join("dst/orig.rs").exists());

        // Drag `orig.rs` alone into `dst` with Copy mode active (prior Shift range included `dst`).
        state.0.controller.borrow_mut().select_explorer_path("orig.rs".to_owned());
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_begin(orig_id)));
        assert!(update_drag_pointer(&mut state.0, 20.0, 10.0, true));
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_copy_mode(true)));
        assert!(poll_drag_tick(&mut state.0, std::time::Instant::now(), 100.0, 0.0, 200.0).is_none());
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_hover(dst_id)));
        dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_drag_release()));
        assert!(dir.join("orig.rs").is_file());
        assert!(dir.join("dst/orig.rs").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dd12_ctrl_c_x_v_f2_inline_rename_and_speed_search_work() {
        use crate::explorer::name_input::NameInputState;
        use crate::workbench_app::input::explorer_view;

        let dir = scratch_ws("dd12-keys");
        fs::create_dir_all(dir.join("dst")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("orig.rs"), "pub fn x() {}\n").unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join(".gitignore"), "target/\n").unwrap_or_else(|e| panic!("{e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline && wb.explorer_has_pending() {
            wb.poll_explorer();
            std::thread::yield_now();
        }
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.left.open = true;
        state.shell.left.active = PanelId::Project;
        state.shell.w6.explorer_tree_focused = true;

        state.controller.borrow_mut().select_explorer_path("orig.rs".to_owned());
        assert_eq!(explorer_view::handle_key(&mut state, 0x43, MOD_CONTROL), Some(true));
        state.controller.borrow_mut().select_explorer_path("dst".to_owned());
        assert_eq!(explorer_view::handle_key(&mut state, 0x56, MOD_CONTROL), Some(true));
        assert!(dir.join("dst/orig.rs").is_file());

        state.controller.borrow_mut().select_explorer_path("orig.rs".to_owned());
        assert_eq!(explorer_view::handle_key(&mut state, 0x58, MOD_CONTROL), Some(true));
        assert!(state.controller.borrow().explorer_is_cut_path("orig.rs"));

        assert_eq!(explorer_view::handle_key(&mut state, 0x71, 0), Some(true));
        assert_eq!(
            state.controller.borrow().explorer_ops().name_input().map(NameInputState::selected_text),
            Some("orig")
        );
        assert_eq!(explorer_view::handle_key(&mut state, VK_ESCAPE, 0), Some(true));
        assert!(state.controller.borrow().explorer_ops().name_input().is_none());

        state.controller.borrow_mut().select_explorer_path(".gitignore".to_owned());
        assert_eq!(explorer_view::handle_key(&mut state, 0x71, 0), Some(true));
        assert_eq!(
            state.controller.borrow().explorer_ops().name_input().map(NameInputState::selected_text),
            Some(".gitignore")
        );
        assert_eq!(explorer_view::handle_key(&mut state, VK_ESCAPE, 0), Some(true));

        assert_eq!(explorer_view::try_handle_speed_search_text(&mut state, "lib"), Some(true));
        assert_eq!(state.controller.borrow().explorer_speed_search().current_path(), Some("pkg/lib.rs"));
        assert_eq!(explorer_view::handle_key(&mut state, VK_ESCAPE, 0), Some(true));
        assert!(!state.controller.borrow().explorer_speed_search().is_active());
        let _ = fs::remove_dir_all(&dir);
    }
}
