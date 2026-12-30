// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 35 Explorer tests: compact-folder full-path hover tooltips, real `Ctrl+Click`/`Shift+Click`
//! multi-select via `held_mods`, uniform selection highlight, batch ops, and empty chain click toggle.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_core::workspace::GitFileStatus;
use kpui::prelude::{HeadlessHost, Px, RowKey, Size, Tx, ValueState, WindowId};

use super::explorer_row_tooltip_for_width;
use crate::explorer::ExplorerRow;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::explorer_view::handle_key;
use crate::workbench_app::messages::explorer_drag::encode_row_click;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::shell_state::PanelId;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("kode-w35-exp-{tag}-{}-{nonce}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/main/java/ja/agent/observability"))
            .unwrap_or_else(|e| panic!("{e}"));
        fs::write(root.join("alpha.rs"), "pub fn alpha() {}\n").unwrap_or_else(|e| panic!("{e}"));
        fs::write(root.join("beta.rs"), "pub fn beta() {}\n").unwrap_or_else(|e| panic!("{e}"));
        fs::write(root.join("gamma.rs"), "pub fn gamma() {}\n").unwrap_or_else(|e| panic!("{e}"));
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        super::set_cut_paths_mirror(Vec::new());
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn settle(controller: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        controller.poll_explorer();
        if !controller.explorer_has_pending() {
            return;
        }
        std::thread::yield_now();
    }
}

fn dispatch(state: &mut ValueState<WorkbenchState>, msg: WorkbenchMsg) {
    reduce_workbench(state, msg, &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn compacted_directory_tooltip_always_exposes_full_uncompacted_relative_path() {
    let row = ExplorerRow {
        key: RowKey::new(42).unwrap_or_else(|| panic!("nonzero key")),
        path: "src/main/java/ja/agent/observability".to_owned(),
        label: "main/java/ja/agent/observability".to_owned(),
        depth: 1,
        has_children: true,
        expanded: false,
        selected: false,
        status: GitFileStatus::Clean,
        dirty_descendant: false,
        badge: None,
    };
    assert_eq!(
        explorer_row_tooltip_for_width(220.0, &row).as_deref(),
        Some("src/main/java/ja/agent/observability")
    );
    assert_eq!(
        explorer_row_tooltip_for_width(600.0, &row).as_deref(),
        Some("src/main/java/ja/agent/observability")
    );
    // Root row keeps tooltip suppressed.
    let root = ExplorerRow {
        depth: 0,
        path: String::new(),
        label: "repo".to_owned(),
        ..row
    };
    assert_eq!(explorer_row_tooltip_for_width(220.0, &root), None);
}

#[test]
fn held_mods_ctrl_and_shift_row_clicks_drive_multi_select_batch_ops_and_uniform_highlight() {
    let scratch = Scratch::new("multiselect");
    let mut wb = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut wb);
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    state.0.shell.activate_panel(PanelId::Project);
    state.0.shell.w6.explorer_tree_focused = true;

    let alpha_id = state.0.paths.borrow_mut().intern("alpha.rs");
    let gamma_id = state.0.paths.borrow_mut().intern("gamma.rs");

    // Plain click selects alpha.rs; Ctrl+Click toggles gamma.rs in and alpha.rs back out.
    state.0.shell.held_mods = 0;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(alpha_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["alpha.rs"]);
    state.0.shell.held_mods = 2;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(gamma_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["alpha.rs", "gamma.rs"]);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(alpha_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["gamma.rs"]);

    // Plain click alpha.rs then Shift+Click gamma.rs selects contiguous range [alpha, beta, gamma].
    state.0.shell.held_mods = 0;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(alpha_id, false)));
    state.0.shell.held_mods = 1;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(gamma_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["alpha.rs", "beta.rs", "gamma.rs"]);

    // Batch Copy / Cut / Delete receive all 3 selected roots cleanly.
    state.0.shell.held_mods = 0;
    assert_eq!(handle_key(&mut state.0, 0x43, 2), Some(true));
    assert_eq!(state.0.shell.w6.explorer_clipboard_count, 3);
    assert!(!state.0.shell.w6.explorer_clipboard_cut);
    assert_eq!(handle_key(&mut state.0, 0x58, 2), Some(true));
    assert_eq!(state.0.shell.w6.explorer_clipboard_count, 3);
    assert!(state.0.shell.w6.explorer_clipboard_cut);
    assert!(super::has_cut_path_mirror_for_test("alpha.rs"));
    assert!(super::has_cut_path_mirror_for_test("beta.rs"));
    assert!(super::has_cut_path_mirror_for_test("gamma.rs"));
    assert_eq!(handle_key(&mut state.0, 0x2E, 0), Some(true));
    assert!(state.0.shell.w6.explorer_trash_confirm.is_some());
    assert!(
        state.0.shell.notice.as_deref().is_some_and(|n| n.contains('3')),
        "expected batch trash notice mentioning 3 items, got {:?}",
        state.0.shell.notice
    );
    assert_uniform_multi_select_highlight(&scratch.0);
}

fn assert_uniform_multi_select_highlight(root: &std::path::Path) {
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.select_explorer_path("alpha.rs".to_owned());
        c.explorer_mut_toggle_select("beta.rs");
    }
    let _ = session.runtime.rebuild_frame();
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let rows = session.controller.borrow_mut().view().explorer_rows;
    let selected_rows: Vec<_> = rows.iter().filter(|r| r.path == "alpha.rs" || r.path == "beta.rs").collect();
    assert_eq!(selected_rows.len(), 2);
    let styles: Vec<_> = selected_rows
        .iter()
        .map(|r| {
            let key = kpui::prelude::NodeKey::from_row(r.key);
            slots.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing row slot for {}", r.path)).style
        })
        .collect();
    assert_eq!(styles[0], styles[1], "all multi-selected rows must share the exact same highlight style");
}

#[test]
fn clicking_compacted_empty_directory_chain_expands_and_collapses_in_one_click() {
    let scratch = Scratch::new("empty-chain");
    let mut wb = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut wb);
    // Ensure we start collapsed regardless of startup auto-expand of the first directory.
    wb.collapse_all_directories();
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    let src_id = state.0.paths.borrow_mut().intern("src");

    // One click expands `src` and follows sole-child chain all the way to `observability`.
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(src_id, true)));
    settle(&mut state.0.controller.borrow_mut());
    let expanded = state.0.controller.borrow().explorer_projected_rows("");
    let chain = expanded
        .iter()
        .find(|r| r.path == "src/main/java/ja/agent/observability")
        .unwrap_or_else(|| panic!("expected compacted empty chain row, got {expanded:?}"));
    assert!(chain.expanded, "empty chain must be expanded after one click");

    // One click on the compacted row collapses the whole chain cleanly.
    let chain_id = state.0.paths.borrow_mut().intern(&chain.path);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(chain_id, true)));
    settle(&mut state.0.controller.borrow_mut());
    let collapsed = state.0.controller.borrow().explorer_projected_rows("");
    assert!(
        collapsed.iter().any(|r| r.path == "src" && !r.expanded),
        "single click must collapse entire compacted empty chain back to src, got {collapsed:?}"
    );
}

#[test]
fn six_level_single_child_package_compacts_on_load_with_file_visible_after_one_click() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("kode-w36-deep-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src/main/java/ja/agent/observability"))
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("src/main/java/ja/agent/observability/App.java"), "class App {}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut wb);

    let rows = wb.explorer_projected_rows("");
    let compacted = rows
        .iter()
        .find(|r| r.path == "src/main/java/ja/agent/observability")
        .unwrap_or_else(|| panic!("expected 6-level compacted row on initial load, got {rows:?}"));
    assert_eq!(compacted.label, "src/main/java/ja/agent/observability");
    assert!(compacted.expanded, "compacted chain must be expanded on load");
    assert!(
        rows.iter().any(|r| r.path == "src/main/java/ja/agent/observability/App.java"),
        "App.java must be immediately visible under the compacted row: {rows:?}"
    );
    assert_eq!(
        explorer_row_tooltip_for_width(280.0, compacted).as_deref(),
        Some("src/main/java/ja/agent/observability")
    );
    let (display, full) = super::label::fit_chain_label(&compacted.label, 220.0, |s| s.chars().count() as f32 * 6.8);
    assert_eq!(full, "src / main / java / ja / agent / observability");
    assert!(display.starts_with("src / ") && display.ends_with("observability"), "display={display}");

    // Collapse the whole chain in one click, then expand straight back to App.java in one click.
    assert!(!wb.toggle_directory(&compacted.path).unwrap_or_else(|e| panic!("{e}")));
    let collapsed = wb.explorer_projected_rows("");
    assert!(collapsed.iter().any(|r| r.path == "src" && !r.expanded));
    assert!(wb.toggle_directory("src").unwrap_or_else(|e| panic!("{e}")));
    settle(&mut wb);
    let reopened = wb.explorer_projected_rows("");
    assert!(reopened.iter().any(|r| r.path == "src/main/java/ja/agent/observability/App.java"));
    let _ = fs::remove_dir_all(&root);
}

fn assert_row_drop_canvas(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    row_key: RowKey,
    expected_border: kpui::types::Color,
    expect_fill: bool,
) {
    use kpui::types::VectorCommand;
    let hl_key = kpui::prelude::NodeKey::from_row(row_key).child(9);
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let hl_slot = slots
        .iter()
        .find(|s| s.key == hl_key)
        .unwrap_or_else(|| panic!("missing drop highlight on row {row_key:?}"));
    let cmds = kernel
        .committed_canvas_commands(session.scopes.left, hl_slot)
        .unwrap_or_else(|| panic!("missing canvas commands on drop highlight"));
    if expect_fill {
        assert!(cmds.iter().any(|c| matches!(c, VectorCommand::FillPolygon { .. })));
    }
    assert!(cmds.iter().any(|c| {
        matches!(c, VectorCommand::StrokePolyline { color, .. } if *color == expected_border)
    }));
}

#[test]
fn drop_target_hover_renders_accent_border_on_valid_folder_and_error_on_descendant() {
    use crate::workbench_app::messages::explorer_drag::{
        encode_drag_begin, encode_drag_hover, encode_drag_release,
    };
    use crate::workbench_app::theme::UiTheme;

    let scratch = Scratch::new("dnd-highlight");
    fs::create_dir_all(scratch.0.join("src/nested")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(scratch.0.join("dst")).unwrap_or_else(|e| panic!("{e}"));
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &scratch.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        settle(&mut c);
        let _ = c.expand_directory("src");
        settle(&mut c);
    }
    let (src_id, nested_id, dst_id) = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut paths = st.0.paths.borrow_mut();
        (paths.intern("src"), paths.intern("src/nested"), paths.intern("dst"))
    };
    let rows = session.controller.borrow().explorer_projected_rows("");
    let dst_key = rows.iter().find(|r| r.path == "dst").unwrap_or_else(|| panic!("dst")).key;
    let nested_key = rows
        .iter()
        .find(|r| r.path == "src/nested")
        .unwrap_or_else(|| panic!("src/nested"))
        .key;
    let colors = UiTheme::Dark.colors();
    let dst_hl_key = kpui::prelude::NodeKey::from_row(dst_key).child(9);
    let nested_hl_key = kpui::prelude::NodeKey::from_row(nested_key).child(9);

    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let idle_slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    assert!(!idle_slots.iter().any(|s| s.key == dst_hl_key));

    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_begin(src_id))).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_hover(dst_id))).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert_row_drop_canvas(&session, dst_key, colors.accent, true);

    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_hover(nested_id))).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert_row_drop_canvas(&session, nested_key, colors.err, false);

    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_release())).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let after_slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    assert!(!after_slots.iter().any(|s| s.key == nested_hl_key || s.key == dst_hl_key));
    assert!(scratch.0.join("src/nested").is_dir());
}
