// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 39 tests for deep compacted `Select Opened File` reveal and `explorer.autoReveal` auto-sync.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::workbench::config::schema::{ConfigProblemSeverity, load_layered_config};
use kode_core::workbench::ConfigTier5;
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, Tx, ValueState, WindowId};

use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::reconcile_explorer_reveal;
use crate::workbench_app::messages::explorer_drag::encode_toggle_auto_reveal;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind, SettingsState};

static NEXT_REVEAL_WS: AtomicU64 = AtomicU64::new(1);

struct DeepScratch(PathBuf);

impl DeepScratch {
    fn new(tag: &str) -> Self {
        let seq = NEXT_REVEAL_WS.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w39-reveal-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/main/java/ja/agent/observability"))
            .unwrap_or_else(|e| panic!("mkdir deep: {e}"));
        fs::write(
            root.join("src/main/java/ja/agent/observability/App.java"),
            "public class App {}\n",
        )
        .unwrap_or_else(|e| panic!("write deep: {e}"));
        // Add enough top-level files that the deep file lies well below the Explorer viewport.
        for i in 0..60 {
            fs::write(root.join(format!("aa_{i:02}.rs")), "pub fn f() {}\n")
                .unwrap_or_else(|e| panic!("write sibling {i}: {e}"));
        }
        fs::write(root.join("zz_tail.rs"), "pub fn tail() {}\n")
            .unwrap_or_else(|e| panic!("write tail: {e}"));
        Self(root)
    }
}

impl Drop for DeepScratch {
    fn drop(&mut self) {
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
fn select_opened_file_expands_deep_compacted_chain_and_centers_viewport() {
    let scratch = DeepScratch::new("deep-locate");
    let mut wb = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("wb: {e}"));
    settle(&mut wb);
    let deep = "src/main/java/ja/agent/observability/App.java";
    wb.open_file(deep).unwrap_or_else(|e| panic!("open deep: {e}"));
    wb.collapse_all_directories();

    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    state.0.shell.activate_panel(PanelId::Project);
    state.0.shell.viewport_height = 420.0;
    state.0.shell.w6.scroll.explorer = 0;

    dispatch(&mut state, WorkbenchMsg::LocateActiveFile);
    settle(&mut state.0.controller.borrow_mut());
    let _ = reconcile_explorer_reveal(&mut state.0);

    let (rows, selected_idx, visible) = {
        let c = state.0.controller.borrow();
        let rows = c.explorer_projected_rows("");
        let idx = c.selected_explorer_row_index("").unwrap_or_else(|| panic!("expected selection"));
        let diff = c.is_diff_toolbar_active();
        let drawer = state.0.shell.drawer_mode_with_diff(state.0.shell.viewport_height, diff);
        let vis = crate::explorer::viewport::visible_rows(
            c.pane_heights(),
            state.0.shell.viewport_height,
            drawer,
            diff,
            false,
        )
        .max(1);
        (rows, idx, vis)
    };
    assert_eq!(rows[selected_idx].path, deep);
    assert!(
        rows.iter().any(|r| r.path == "src/main/java/ja/agent/observability" && r.expanded),
        "compacted ancestor chain must be expanded"
    );
    let scroll = state.0.shell.w6.scroll.explorer;
    let total = rows.len();
    let expected_scroll = selected_idx
        .saturating_sub(visible / 2)
        .min(total.saturating_sub(visible));
    assert_eq!(scroll, expected_scroll, "reveal must center row inside viewport");
    assert!(selected_idx >= scroll && selected_idx < scroll + visible);
}

#[test]
fn always_select_opened_file_toggle_persists_valid_jsonc_and_auto_syncs_without_stealing_focus() {
    let scratch = DeepScratch::new("auto-reveal");
    let settings_path = scratch.0.join("settings.jsonc");
    let settings = SettingsState::default().with_file_path(settings_path.clone());
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(viewport),
        &scratch.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    settle(&mut session.controller.borrow_mut());

    // Open Explorer options popover and confirm Always Select Opened File item is emitted.
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::ExplorerMore))
        .unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let overlay_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let expected_label = crate::workbench_app::i18n::tr("explorer-menu-always-select-opened");
    assert!(
        overlay_slots.iter().enumerate().any(|(idx, _)| {
            matches!(
                session.runtime.kernel().committed_a11y(session.scopes.overlay, idx as u32),
                Some((SemanticRole::MenuItem, name)) if name == expected_label
            )
        }),
        "Explorer options popup must expose '{expected_label}'"
    );

    // Toggle Always Select Opened File ON -> persists explorer.autoReveal=true with zero schema errors.
    session
        .dispatch_message(WorkbenchMsg::ExplorerDrag(encode_toggle_auto_reveal()))
        .unwrap_or_else(|e| panic!("{e}"));
    let disk = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("read settings: {e}"));
    let validation = load_layered_config(&[(ConfigTier5::Global, "settings.jsonc", &disk)]);
    assert!(
        validation.problems.iter().all(|p| p.severity != ConfigProblemSeverity::Error),
        "explorer.autoReveal must validate cleanly: {:?}",
        validation.problems
    );
    let reloaded = SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(reloaded.explorer_auto_reveal);

    // Open two files; collapse Explorer; switching active tab auto-reveals without stealing editor focus.
    let deep = "src/main/java/ja/agent/observability/App.java";
    let (v_top, v_deep) = {
        let mut c = session.controller.borrow_mut();
        let v_top = c.open_file("aa_00.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
        let v_deep = c.open_file(deep).unwrap_or_else(|e| panic!("{e}")).view_id();
        c.activate_view(v_top).unwrap_or_else(|e| panic!("{e}"));
        c.collapse_all_directories();
        (v_top, v_deep)
    };
    session
        .dispatch_message(WorkbenchMsg::ActivateTab(v_deep))
        .unwrap_or_else(|e| panic!("{e}"));
    settle(&mut session.controller.borrow_mut());
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(st.0.shell.active_input, ActiveInput::Editor);
        assert!(!st.0.shell.w6.explorer_tree_focused, "auto-reveal must not steal editor focus");
    }
    let rows = session.controller.borrow().explorer_projected_rows("");
    let idx = session.controller.borrow().selected_explorer_row_index("").unwrap_or_else(|| panic!("no auto-revealed selection"));
    assert_eq!(rows[idx].path, deep);

    // Toggle OFF stops auto-reveal on subsequent tab switches.
    session
        .dispatch_message(WorkbenchMsg::ExplorerDrag(encode_toggle_auto_reveal()))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}")).explorer_auto_reveal);
    session
        .dispatch_message(WorkbenchMsg::ActivateTab(v_top))
        .unwrap_or_else(|e| panic!("{e}"));
    let idx_after_off = session.controller.borrow().selected_explorer_row_index("").unwrap_or_else(|| panic!("no selection"));
    assert_eq!(rows[idx_after_off].path, deep, "auto-reveal off must not change explorer selection");

    drop(session);
}

#[test]
fn locate_active_file_moves_selection_from_sibling_to_deep_java_and_invalidates_left() {
    use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
    use crate::workbench_app::regions::RegionMask;

    let scratch = DeepScratch::new("move-highlight");
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        HeadlessHost::new(viewport),
        &scratch.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    settle(&mut session.controller.borrow_mut());

    // Open and select a sibling top-level file, then switch active editor to nested App.java.
    let deep = "src/main/java/ja/agent/observability/App.java";
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("aa_00.rs").unwrap_or_else(|e| panic!("{e}"));
        c.select_explorer_path("aa_00.rs".to_owned());
        c.open_file(deep).unwrap_or_else(|e| panic!("{e}"));
    }
    let before = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        ImpactSnapshot::capture(&st.0)
    };
    session
        .dispatch_message(WorkbenchMsg::LocateActiveFile)
        .unwrap_or_else(|e| panic!("{e}"));
    settle(&mut session.controller.borrow_mut());
    let after = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        ImpactSnapshot::capture(&st.0)
    };
    assert!(
        diff_impact_snapshots(&before, &after).contains(RegionMask::LEFT),
        "LocateActiveFile must invalidate REGION_LEFT"
    );

    let (rows, selected_idx) = {
        let c = session.controller.borrow();
        let rows = c.explorer_projected_rows("");
        let idx = c.selected_explorer_row_index("").unwrap_or_else(|| panic!("expected selection"));
        (rows, idx)
    };
    assert_eq!(rows[selected_idx].path, deep);
    assert!(rows[selected_idx].selected);
    assert!(
        rows.iter().all(|r| r.path != "aa_00.rs" || !r.selected),
        "previous sibling row must lose selection highlight"
    );
    drop(session);
}
