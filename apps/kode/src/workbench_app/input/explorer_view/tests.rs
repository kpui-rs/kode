// @author kongweiguang
#![deny(unsafe_code)]

use super::*;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::{WorkbenchMsg, reduce_workbench};
use kpui::prelude::{Tx, ValueState, WindowId};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Scratch(std::path::PathBuf);

impl Scratch {
    /// Keeps each filesystem fixture isolated from the user's workspace and other tests.
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "kode-explorer-wave2-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(root.join("alpha")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("beta")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("alpha/child.rs"), "fn child() {}\n")
            .unwrap_or_else(|e| panic!("{e}"));
        for index in 0..80 {
            std::fs::write(root.join(format!("file{index:02}.rs")), "fn f() {}\n")
                .unwrap_or_else(|e| panic!("{e}"));
        }
        Self(root)
    }
}

impl Drop for Scratch {
    /// Deletes only the temporary directory owned by this fixture.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Waits for lazy directory batches without depending on the native GUI loop.
fn settle(controller: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        controller.poll_explorer();
        if !controller.explorer_has_pending() {
            return;
        }
        std::thread::yield_now();
    }
    panic!("Explorer did not settle");
}

/// Delivers the same typed reducer messages used by the emitted row and disclosure bindings.
fn dispatch(state: &mut ValueState<WorkbenchState>, message: WorkbenchMsg) {
    reduce_workbench(state, message, &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
}

/// Reads the expanded state from the full projection rather than a viewport slice.
fn expanded(state: &ValueState<WorkbenchState>, path: &str) -> bool {
    state
        .0
        .controller
        .borrow()
        .explorer_projected_rows("")
        .iter()
        .find(|row| row.path == path)
        .unwrap_or_else(|| panic!("missing {path}"))
        .expanded
}

#[test]
fn row_click_selects_chevron_toggles_and_double_click_is_scoped_to_one_row() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(controller)),
        WindowId::INVALID,
    ));
    let alpha = state.0.paths.borrow_mut().intern("alpha");
    let beta = state.0.paths.borrow_mut().intern("beta");
    let click = crate::workbench_app::messages::explorer_drag::encode_row_click;
    let alpha_initial = expanded(&state, "alpha");
    let beta_initial = expanded(&state, "beta");
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(alpha, true)));
    assert_eq!(expanded(&state, "alpha"), alpha_initial);
    assert!(state.0.shell.w6.explorer_tree_focused);
    assert!(
        state
            .0
            .controller
            .borrow()
            .explorer_projected_rows("")
            .iter()
            .any(|row| row.path == "alpha" && row.selected)
    );
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(beta, true)));
    assert_eq!(expanded(&state, "beta"), beta_initial);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(beta, true)));
    settle(&mut state.0.controller.borrow_mut());
    assert_ne!(expanded(&state, "beta"), beta_initial);
    dispatch(&mut state, WorkbenchMsg::ToggleDir(alpha));
    settle(&mut state.0.controller.borrow_mut());
    assert_ne!(expanded(&state, "alpha"), alpha_initial);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(alpha, true)));
    assert_ne!(expanded(&state, "alpha"), alpha_initial);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(alpha, true)));
    settle(&mut state.0.controller.borrow_mut());
    assert_eq!(expanded(&state, "alpha"), alpha_initial);
}

#[test]
fn clicking_a_file_selects_and_opens_it_without_moving_the_explorer() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = ValueState(new_state(controller));
    state.0.shell.viewport_height = 350.0;
    state.0.shell.w6.scroll.explorer = 20;
    let _ = reconcile(&mut state.0);
    let anchor = state.0.shell.w6.explorer_scroll_anchor.clone();
    let file = state.0.paths.borrow_mut().intern("file55.rs");
    let click = crate::workbench_app::messages::explorer_drag::encode_row_click(file, false);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click));
    assert_eq!(
        state.0.controller.borrow().active_relative_path(),
        "file55.rs"
    );
    assert!(
        state
            .0
            .controller
            .borrow()
            .explorer_projected_rows("")
            .iter()
            .any(|row| row.path == "file55.rs" && row.selected)
    );
    assert_eq!(state.0.shell.w6.explorer_scroll_anchor, anchor);
    assert_eq!(state.0.shell.w6.scroll.explorer, 20);
    assert!(!state.0.shell.w6.explorer_tree_focused);
}

#[test]
fn explorer_keyboard_navigation_uses_the_focused_projected_tree() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = new_state(controller);
    let alpha = state.paths.borrow_mut().intern("alpha");
    let click = crate::workbench_app::messages::explorer_drag::encode_row_click(alpha, true);
    let mut wrapped = ValueState(state);
    dispatch(&mut wrapped, WorkbenchMsg::ExplorerDrag(click));
    let initial = expanded(&wrapped, "alpha");
    assert_eq!(handle_key(&mut wrapped.0, 0x20, 0), Some(true));
    settle(&mut wrapped.0.controller.borrow_mut());
    assert_ne!(expanded(&wrapped, "alpha"), initial);
    let key = if initial { 0x27 } else { 0x25 };
    assert_eq!(handle_key(&mut wrapped.0, key, 0), Some(true));
    settle(&mut wrapped.0.controller.borrow_mut());
    assert_eq!(expanded(&wrapped, "alpha"), initial);
    state = wrapped.0;
    assert!(!super::super::filter::editor_owns_input(&state));
}

#[test]
fn switching_tabs_keeps_the_anchor_and_explicit_locate_reveals_the_active_file() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    controller
        .open_file("file00.rs")
        .unwrap_or_else(|e| panic!("{e}"));
    controller
        .open_file("file79.rs")
        .unwrap_or_else(|e| panic!("{e}"));
    let ids = controller.live_tab_view_ids();
    let last = *ids.last().unwrap_or_else(|| panic!("no tab"));
    let first = ids[ids.len() - 2];
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(controller)),
        WindowId::INVALID,
    ));
    state.0.shell.viewport_height = 350.0;
    state.0.shell.w6.scroll.explorer = 10;
    let _ = reconcile(&mut state.0);
    let before = state.0.shell.w6.explorer_scroll_anchor.clone();
    let offset = state.0.shell.w6.scroll.explorer;
    dispatch(
        &mut state,
        WorkbenchMsg::ActivateTab(kode_core::services::ViewId::new(first)),
    );
    dispatch(
        &mut state,
        WorkbenchMsg::ActivateTab(kode_core::services::ViewId::new(last)),
    );
    assert_eq!(state.0.shell.w6.scroll.explorer, offset);
    assert_eq!(state.0.shell.w6.explorer_scroll_anchor, before);
    dispatch(&mut state, WorkbenchMsg::LocateActiveFile);
    settle(&mut state.0.controller.borrow_mut());
    let _ = super::super::reconcile_explorer_reveal(&mut state.0);
    let selected = state
        .0
        .controller
        .borrow()
        .selected_explorer_row_index("")
        .unwrap_or_else(|| panic!("no selection"));
    assert!(state.0.shell.w6.scroll.explorer > offset);
    assert!(selected >= state.0.shell.w6.scroll.explorer);
}

#[test]
fn filesystem_insert_delete_and_rename_reconcile_the_live_anchor() {
    use kode_core::workspace::FsChangeEvent;
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = new_state(controller);
    state.shell.viewport_height = 350.0;
    state.shell.w6.scroll.explorer = 30;
    let _ = reconcile(&mut state);
    let initial = state.shell.w6.explorer_scroll_anchor.clone();
    std::fs::write(scratch.0.join("000-insert.rs"), "fn f() {}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    state
        .controller
        .borrow_mut()
        .apply_workspace_changes(&[FsChangeEvent::Created("000-insert.rs".to_owned())])
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = reconcile(&mut state);
    assert_eq!(
        state.shell.w6.explorer_scroll_anchor.anchor_key,
        initial.anchor_key
    );
    let after_insert = state.controller.borrow().explorer_projected_rows("");
    assert!(after_insert.iter().any(|row| row.path == "000-insert.rs"));
    assert_eq!(
        after_insert[state.shell.w6.scroll.explorer].key,
        initial
            .anchor_key
            .unwrap_or_else(|| panic!("missing anchor"))
    );

    let old = state.shell.w6.explorer_scroll_anchor.anchor_path.clone();
    let renamed = "file40-renamed.rs";
    std::fs::rename(scratch.0.join(&old), scratch.0.join(renamed))
        .unwrap_or_else(|e| panic!("{e}"));
    state
        .controller
        .borrow_mut()
        .apply_workspace_changes(&[FsChangeEvent::Renamed {
            from: old,
            to: renamed.to_owned(),
        }])
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = reconcile(&mut state);
    let rows = state.controller.borrow().explorer_projected_rows("");
    let renamed_index = rows
        .iter()
        .position(|row| row.path == renamed)
        .unwrap_or_else(|| panic!("missing renamed row"));
    let top = state.shell.w6.scroll.explorer;
    let controller = state.controller.borrow();
    let diff = controller.is_diff_toolbar_active();
    let drawer = state
        .shell
        .drawer_mode_with_diff(state.shell.viewport_height, diff);
    let heights = controller.pane_heights();
    let visible = heights
        .side_panel_visible_rows(
            heights.explorer_tree_px,
            state.shell.viewport_height,
            drawer,
            diff,
            0.0,
            TREE_ROW,
        )
        .max(1);
    drop(controller);
    assert!(renamed_index >= top && renamed_index < top + visible);
    let deleted = state.shell.w6.explorer_scroll_anchor.anchor_path.clone();
    std::fs::remove_file(scratch.0.join(&deleted)).unwrap_or_else(|e| panic!("{e}"));
    state
        .controller
        .borrow_mut()
        .apply_workspace_changes(&[FsChangeEvent::Removed(deleted)])
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = reconcile(&mut state);
    assert_eq!(state.shell.w6.scroll.explorer, top.saturating_sub(1));
}

/// Wraps a prepared controller in the app's ordinary shell and path interner.
fn new_state(controller: KodeWorkbench) -> WorkbenchState {
    WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID)
}

#[test]
fn fractional_anchor_reaches_the_view_after_row_height_scaling() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = new_state(controller);
    state.shell.viewport_height = 350.0;
    state.shell.w6.scroll.explorer = 10;
    let _ = reconcile(&mut state);
    state.shell.w6.explorer_scroll_anchor.row_height_px = TREE_ROW / 2.0;
    state.shell.w6.explorer_scroll_anchor.intra_row_offset_px = 5.0;
    let controller = state.controller.borrow();
    let drawer = state
        .shell
        .drawer_mode_with_diff(state.shell.viewport_height, false);
    let view = controller.view_for_viewport_with_terminal_rows(
        kpui::prelude::Size::new(
            kpui::prelude::Px(state.shell.viewport_width),
            kpui::prelude::Px(state.shell.viewport_height),
        ),
        drawer,
        &state.shell.w6.scroll,
        None,
        Some(&state.shell.w6.explorer_scroll_anchor),
        0,
    );
    assert_eq!(view.explorer_scroll_offset, 10);
    assert_eq!(view.explorer_intra_row_offset_px, 10.0);
}

#[test]
fn filtered_wheel_and_rendered_slice_share_the_same_count_and_limit() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = new_state(controller);
    state.shell.viewport_height = 350.0;
    state.shell.w6.explorer_filter_open = true;
    state.shell.w6.explorer_filter_query = "file7".to_owned();
    state.shell.w6.last_scroll_region =
        Some(crate::workbench_app::shell_state::ScrollRegion::LeftDock(
            crate::workbench_app::shell_state::PanelId::Project,
        ));
    let _ = reconcile(&mut state);
    let _ = super::super::wheel::handle_wheel_scroll(&mut state, 10_000);
    let controller = state.controller.borrow();
    let filter = state.shell.w6.active_explorer_filter();
    let rows = controller.explorer_projected_rows(filter);
    let diff = controller.is_diff_toolbar_active();
    let drawer = state
        .shell
        .drawer_mode_with_diff(state.shell.viewport_height, diff);
    let view = controller.view_for_viewport_with_terminal_rows(
        kpui::prelude::Size::new(
            kpui::prelude::Px(state.shell.viewport_width),
            kpui::prelude::Px(state.shell.viewport_height),
        ),
        drawer,
        &state.shell.w6.scroll,
        Some(filter),
        Some(&state.shell.w6.explorer_scroll_anchor),
        0,
    );
    assert_eq!(view.explorer_total_rows, rows.len());
    assert_eq!(view.explorer_scroll_offset, state.shell.w6.scroll.explorer);
    assert_eq!(
        view.explorer_rows.first(),
        rows.get(view.explorer_scroll_offset)
    );
    let visible = crate::explorer::viewport::visible_rows(
        controller.pane_heights(),
        state.shell.viewport_height,
        drawer,
        diff,
        true,
    )
    .max(1);
    assert_eq!(
        view.explorer_scroll_offset,
        rows.len().saturating_sub(visible)
    );
}
