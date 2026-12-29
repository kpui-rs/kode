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
fn single_click_toggles_folder_and_double_click_second_half_is_ignored() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(controller)),
        WindowId::INVALID,
    ));
    let alpha = state.0.paths.borrow_mut().intern("alpha");
    let click = crate::workbench_app::messages::explorer_drag::encode_row_click;
    let initial = expanded(&state, "alpha");
    // A single click on the row body toggles the folder immediately (Winc-style).
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(alpha, true)));
    settle(&mut state.0.controller.borrow_mut());
    assert_ne!(expanded(&state, "alpha"), initial);
    assert!(state.0.shell.w6.explorer_tree_focused);
    let after_first = expanded(&state, "alpha");
    // The second half of a fast double-click must not toggle back.
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(alpha, true)));
    settle(&mut state.0.controller.borrow_mut());
    assert_eq!(expanded(&state, "alpha"), after_first);
    // The chevron toggle path still expands/collapses directly.
    dispatch(&mut state, WorkbenchMsg::ToggleDir(alpha));
    settle(&mut state.0.controller.borrow_mut());
    assert_ne!(expanded(&state, "alpha"), after_first);
}

#[test]
fn empty_folder_single_click_expands_and_collapses_without_stuck_children() {
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.0.join("empty")).unwrap_or_else(|e| panic!("{e}"));
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(controller)),
        WindowId::INVALID,
    ));
    let empty = state.0.paths.borrow_mut().intern("empty");
    let click = crate::workbench_app::messages::explorer_drag::encode_row_click;
    let initial = expanded(&state, "empty");
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(empty, true)));
    settle(&mut state.0.controller.borrow_mut());
    assert_ne!(expanded(&state, "empty"), initial);
    let has_child = state
        .0
        .controller
        .borrow()
        .explorer_projected_rows("")
        .iter()
        .any(|row| row.path.starts_with("empty/"));
    assert!(!has_child, "empty folder must not synthesize children");
    dispatch(&mut state, WorkbenchMsg::ToggleDir(empty));
    settle(&mut state.0.controller.borrow_mut());
    assert_eq!(expanded(&state, "empty"), initial);
}

#[test]
fn keyboard_f2_rename_and_delete_drive_ops_for_the_selected_file() {
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    let mut state = ValueState(new_state(controller));
    state.0.shell.left.open = true;
    state.0.shell.left.active = PanelId::Project;
    let file = state.0.paths.borrow_mut().intern("file10.rs");
    let click = crate::workbench_app::messages::explorer_drag::encode_row_click;
    // Single-click a file: it opens and the tree keeps keyboard focus.
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(click(file, false)));
    assert!(state.0.shell.w6.explorer_tree_focused);
    assert_eq!(
        state.0.controller.borrow().active_relative_path(),
        "file10.rs"
    );

    // F2 starts an inline rename seeded with the full file name and invalidates the LEFT dock.
    let pre = crate::workbench_app::messages::impact::ImpactSnapshot::capture(&state.0);
    assert_eq!(handle_key(&mut state.0, 0x71, 0), Some(true));
    let post = crate::workbench_app::messages::impact::ImpactSnapshot::capture(&state.0);
    assert!(crate::workbench_app::messages::impact::diff_impact_snapshots(&pre, &post).contains(crate::workbench_app::regions::RegionMask::LEFT));
    let rename = state.0.shell.w6.explorer_rename_prompt.clone();
    let (target, draft) = rename.unwrap_or_else(|| panic!("expected F2 rename prompt"));
    assert_eq!(target, "file10.rs");
    assert_eq!(draft, "file10.rs");
    // Cancel via inline Esc restores the tree without renaming anything.
    assert_eq!(handle_key(&mut state.0, 0x1B, 0), Some(true));
    assert!(state.0.shell.w6.explorer_rename_prompt.is_none());
    assert!(scratch.0.join("file10.rs").exists());

    // Delete opens the trash confirmation for the selected file.
    assert_eq!(handle_key(&mut state.0, 0x2E, 0), Some(true));
    let trash = state.0.shell.w6.explorer_trash_confirm.clone();
    let (trash_path, is_dir) = trash.unwrap_or_else(|| panic!("expected trash confirmation"));
    assert_eq!(trash_path, "file10.rs");
    assert!(!is_dir);
    dispatch(&mut state, WorkbenchMsg::ExplorerTrashCancel);
    assert!(state.0.shell.w6.explorer_trash_confirm.is_none());
    assert!(scratch.0.join("file10.rs").exists());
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
    // Winc keeps tree keyboard focus after opening a file so F2/arrow keys keep working.
    assert!(state.0.shell.w6.explorer_tree_focused);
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
    // The single click already toggled the folder open (Winc-style), so baseline after the click.
    let after_click = expanded(&wrapped, "alpha");
    assert_eq!(handle_key(&mut wrapped.0, 0x20, 0), Some(true));
    settle(&mut wrapped.0.controller.borrow_mut());
    assert_ne!(expanded(&wrapped, "alpha"), after_click);
    let now = expanded(&wrapped, "alpha");
    let key = if now { 0x25 } else { 0x27 };
    assert_eq!(handle_key(&mut wrapped.0, key, 0), Some(true));
    settle(&mut wrapped.0.controller.borrow_mut());
    assert_eq!(expanded(&wrapped, "alpha"), after_click);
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
            PanelId::Project,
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

#[test]
fn hundred_external_add_remove_refreshes_keep_scroll_and_selection() {
    use kode_core::workspace::FsChangeEvent;
    let scratch = Scratch::new();
    let mut controller = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut controller);
    controller.select_explorer_path("file40.rs".to_owned());
    let mut state = new_state(controller);
    state.shell.viewport_height = 350.0;
    state.shell.w6.scroll.explorer = 25;
    let _ = reconcile(&mut state);
    let anchor_key = state.shell.w6.explorer_scroll_anchor.anchor_key;
    assert!(anchor_key.is_some(), "expected a captured anchor key");
    for step in 0..100 {
        let extra = format!("000-step{step:03}.rs");
        std::fs::write(scratch.0.join(&extra), "fn f() {}\n").unwrap_or_else(|e| panic!("{e}"));
        state
            .controller
            .borrow_mut()
            .apply_workspace_changes(&[FsChangeEvent::Created(extra.clone())])
            .unwrap_or_else(|e| panic!("{e}"));
        let _ = reconcile(&mut state);
        assert_eq!(
            state.shell.w6.explorer_scroll_anchor.anchor_key, anchor_key,
            "insertion {step} must keep the anchored top row"
        );
        assert!(
            state
                .controller
                .borrow()
                .explorer_projected_rows("")
                .iter()
                .any(|row| row.path == "file40.rs" && row.selected),
            "insertion {step} must preserve selection"
        );
        std::fs::remove_file(scratch.0.join(&extra)).unwrap_or_else(|e| panic!("{e}"));
        state
            .controller
            .borrow_mut()
            .apply_workspace_changes(&[FsChangeEvent::Removed(extra.clone())])
            .unwrap_or_else(|e| panic!("{e}"));
        let _ = reconcile(&mut state);
        assert_eq!(
            state.shell.w6.explorer_scroll_anchor.anchor_key, anchor_key,
            "removal {step} must keep the anchored top row"
        );
        assert!(
            state
                .controller
                .borrow()
                .explorer_projected_rows("")
                .iter()
                .any(|row| row.path == "file40.rs" && row.selected),
            "removal {step} must preserve selection"
        );
    }
}
