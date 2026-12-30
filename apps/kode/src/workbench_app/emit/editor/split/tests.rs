// @author kongweiguang
//! Unit tests for split-pane size clamping, 160px minimums, and unified semantic node keys.

use super::*;

#[test]
fn compute_split_pane_widths_clamps_ratio_and_reserves_divider() {
    assert_eq!(compute_split_pane_widths(1001.0, 0.5), (500.0, 500.0));
    assert_eq!(compute_split_pane_widths(1001.0, 0.05), (200.0, 800.0));
    assert_eq!(compute_split_pane_widths(1001.0, 0.99), (800.0, 200.0));
    assert_eq!(compute_split_pane_widths(801.0, f32::NAN), (400.0, 400.0));
    assert_eq!(compute_split_pane_widths(0.5, 0.5), (0.0, 0.0));
}

#[test]
fn compute_split_pane_sizes_enforces_160px_minimum_on_both_sides() {
    let (a, b) = compute_split_pane_sizes(501.0, 0.2);
    assert_eq!(a, 160.0);
    assert_eq!(b, 340.0);
    let (c, d) = compute_split_pane_sizes(501.0, 0.8);
    assert_eq!(c, 340.0);
    assert_eq!(d, 160.0);
    assert_eq!(compute_split_pane_sizes(1001.0, f32::NAN), (500.0, 500.0));
}

#[test]
fn split_semantic_node_keys_are_distinct_across_arbitrary_panes() {
    assert_eq!(pane_divider_key(0), SPLIT_DIVIDER_KEY);
    let keys = [
        split_pane_node_key(EditorGroupId::Primary),
        split_pane_node_key(EditorGroupId::Secondary),
        pane_node_key(2),
        split_tabbar_node_key(EditorGroupId::Primary),
        split_tabbar_node_key(EditorGroupId::Secondary),
        pane_tabbar_key(2),
        split_surface_node_key(EditorGroupId::Primary),
        split_surface_node_key(EditorGroupId::Secondary),
        pane_surface_key(2),
        pane_lines_key(0),
        pane_lines_key(1),
        pane_lines_key(2),
        pane_scrollbar_key(0),
        pane_scrollbar_key(1),
        pane_scrollbar_key(2),
        SPLIT_DIVIDER_KEY,
        pane_divider_key(1),
    ];
    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
            assert_ne!(keys[i], keys[j], "key collision at ({i}, {j})");
        }
    }
}

#[derive(Debug)]
struct RecordingA11yHost {
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
    latest_controls: std::rc::Rc<std::cell::RefCell<Vec<kpui::host::SemanticControl>>>,
}

impl kpui::prelude::RuntimeHost for RecordingA11yHost {
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn present(&mut self, _plan: &kpui::prelude::FramePlan) -> Result<(), kpui::prelude::HostError> {
        Ok(())
    }
    fn publish_accessibility_snapshot(
        &mut self,
        controls: &[kpui::host::SemanticControl],
    ) -> Result<(), kpui::prelude::HostError> {
        let mut slot = self.latest_controls.borrow_mut();
        slot.clear();
        slot.extend_from_slice(controls);
        Ok(())
    }
    fn capabilities(&self) -> kpui::prelude::HostCapabilities {
        kpui::prelude::HostCapabilities::default()
    }
    fn next_event(&mut self) -> Result<Option<kpui::platform::PlatformEvent>, kpui::prelude::HostError> {
        Ok(None)
    }
}

impl crate::fixture::host::HitTestHostExt for RecordingA11yHost {}

fn temp_test_dir(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w18-a11y-{label}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn collect_document_controls(
    controls: &[kpui::host::SemanticControl],
) -> Vec<kpui::host::SemanticControl> {
    controls
        .iter()
        .filter(|c| c.role == kpui::prelude::SemanticRole::Document)
        .cloned()
        .collect()
}

#[test]
fn split_down_and_split_right_emit_two_distinct_document_a11y_nodes() {
    use kpui::prelude::{Px, Size, WindowId};

    let dir = temp_test_dir("axes");
    let _ = std::fs::write(dir.join("alpha.rs"), "pub fn alpha_marker() {}\n");
    let _ = std::fs::write(dir.join("beta.rs"), "pub fn beta_marker() {}\n");
    let captured = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let host = RecordingA11yHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        latest_controls: std::rc::Rc::clone(&captured),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        let va = wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("open a: {e}")).view_id();
        let vb = wb.open_file("beta.rs").unwrap_or_else(|e| panic!("open b: {e}")).view_id();
        wb.split_layout_mut().open_view_in_group(EditorGroupId::Primary, va);
        wb.split_layout_mut().open_view_in_group(EditorGroupId::Secondary, vb);
        wb.split_layout_mut().set_axis(SplitAxisKind::Vertical);
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild split down: {e}"));
    let down_docs = collect_document_controls(&captured.borrow());
    assert_eq!(down_docs.len(), 2, "Split Down must expose 2 Document nodes: {down_docs:?}");
    let (d1, d2) = (&down_docs[0], &down_docs[1]);
    assert_eq!(d1.name, "alpha.rs");
    assert_eq!(d2.name, "beta.rs");
    assert!(d1.value.as_deref().is_some_and(|v| v.contains("alpha_marker")));
    assert!(d2.value.as_deref().is_some_and(|v| v.contains("beta_marker")));
    assert!(
        d2.bounds.origin.y.0 > d1.bounds.origin.y.0 + 100,
        "Split Down must stack panes vertically: p1={:?}, p2={:?}",
        d1.bounds,
        d2.bounds
    );

    session.controller.borrow_mut().split_layout_mut().set_axis(SplitAxisKind::Horizontal);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild split right: {e}"));
    let right_docs = collect_document_controls(&captured.borrow());
    assert_eq!(right_docs.len(), 2, "Split Right must expose 2 Document nodes: {right_docs:?}");
    let (r1, r2) = (&right_docs[0], &right_docs[1]);
    assert_eq!(r1.name, "alpha.rs");
    assert_eq!(r2.name, "beta.rs");
    assert!(
        r2.bounds.origin.x.0 > r1.bounds.origin.x.0 + 100,
        "Split Right must lay panes side-by-side: p1={:?}, p2={:?}",
        r1.bounds,
        r2.bounds
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_file_split_disambiguates_document_a11y_names_by_pane() {
    use kpui::prelude::{Px, Size, WindowId};

    let dir = temp_test_dir("same-file");
    let _ = std::fs::write(dir.join("shared.rs"), "pub fn shared_fn() {}\n");
    let captured = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let host = RecordingA11yHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        latest_controls: std::rc::Rc::clone(&captured),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        let _ = wb.open_file("shared.rs").unwrap_or_else(|e| panic!("open: {e}"));
        wb.split_right().unwrap_or_else(|e| panic!("split_right: {e}"));
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let docs = collect_document_controls(&captured.borrow());
    assert_eq!(docs.len(), 2, "same-file split must expose 2 Document nodes: {docs:?}");
    assert_ne!(docs[0].name, docs[1].name);
    assert!(docs[0].name.contains("shared.rs") && docs[0].name.contains("1"));
    assert!(docs[1].name.contains("shared.rs") && docs[1].name.contains("2"));
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_active_and_inactive_tab_underlines_use_accent_vs_divider_in_dark_and_light() {
    use crate::workbench_app::emit::editor::tabs::TAB_UNDERLINE_CHILD;
    use crate::workbench_app::theme::{DARK, LIGHT, UiTheme};
    use kpui::prelude::{Px, Size, WindowId};

    for (theme, colors) in [(UiTheme::Dark, DARK), (UiTheme::Light, LIGHT)] {
        let dir = temp_test_dir(&format!("underline-{theme:?}"));
        let _ = std::fs::write(dir.join("alpha.rs"), "pub fn a() {}\n");
        let _ = std::fs::write(dir.join("beta.rs"), "pub fn b() {}\n");
        let host = RecordingA11yHost {
            viewport: Size::new(Px(1280.0), Px(820.0)),
            latest_controls: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
        };
        let settings_state = crate::workbench_app::shell_state::SettingsState {
            theme,
            ..Default::default()
        };
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            settings_state,
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init: {e}"));
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::SetTheme(theme))
            .unwrap_or_else(|e| panic!("set theme: {e}"));
        let (va, vb) = {
            let mut wb = session.controller.borrow_mut();
            let va = wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
            let vb = wb.open_file("beta.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
            wb.split_layout_mut().open_view_in_group(EditorGroupId::Primary, va);
            wb.split_layout_mut().open_view_in_group(EditorGroupId::Secondary, vb);
            wb.focus_split_group(EditorGroupId::Secondary).unwrap_or_else(|e| panic!("{e}"));
            (va, vb)
        };
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.editor)
            .unwrap_or(&[]);
        let p_ul_key = pane_tabbar_key(0).child(1).child(va.raw()).child(TAB_UNDERLINE_CHILD);
        let s_ul_key = pane_tabbar_key(1).child(1).child(vb.raw()).child(TAB_UNDERLINE_CHILD);
        let p_ul = slots.iter().find(|s| s.key == p_ul_key).unwrap_or_else(|| panic!("{theme:?}: missing primary underline"));
        let s_ul = slots.iter().find(|s| s.key == s_ul_key).unwrap_or_else(|| panic!("{theme:?}: missing secondary underline"));
        let p_bg = session.runtime.style_table().get(p_ul.style).unwrap_or_else(|e| panic!("{e}")).paint().background();
        let s_bg = session.runtime.style_table().get(s_ul.style).unwrap_or_else(|e| panic!("{e}")).paint().background();
        assert_ne!(p_bg, s_bg, "{theme:?}: active and inactive split tab underlines must differ");
        assert_eq!(s_bg, kpui::prelude::ColorVal::literal(colors.accent_fill));
        assert_eq!(p_bg, kpui::prelude::ColorVal::literal(colors.divider));
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn split_commands_move_to_opposite_group_ctrl_alt_right_and_alt_z_word_wrap() {
    use crate::workbench_app::emit::editor::tab_menu::{TabContextMenuAction, TabContextMenuState};
    use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
    use crate::workbench_app::services::notifications::ToastSeverity;
    use kpui::platform::PlatformEvent;
    use kpui::prelude::WindowId;

    // Command round-trip no longer collides with Find IDs 220..=229.
    assert_eq!(Command::decode(Command::MoveTabToOtherPane.raw()), WorkbenchMsg::MoveTabToOtherPane);
    assert_eq!(Command::decode(Command::FocusNextPane.raw()), WorkbenchMsg::FocusNextPane);
    assert_eq!(Command::decode(267), WorkbenchMsg::FocusPrevPane);
    assert_eq!(TabContextMenuAction::from_raw(TabContextMenuAction::MoveToOppositeGroup.raw()), Some(TabContextMenuAction::MoveToOppositeGroup));

    let mut menu = TabContextMenuState::closed();
    menu.open_at(kode_core::services::ViewId::new(1), EditorGroupId::Primary, "a.rs", None);
    assert!(!TabContextMenuAction::MoveToOppositeGroup.is_enabled(&menu));
    menu.split_active = true;
    assert!(TabContextMenuAction::MoveToOppositeGroup.is_enabled(&menu));

    let dir = temp_test_dir("w43-keys");
    let long = format!("    {} {} {}", "alpha".repeat(10), "beta".repeat(10), "gamma".repeat(10));
    let _ = std::fs::write(dir.join("a.rs"), &long);
    let _ = std::fs::write(dir.join("b.rs"), "pub fn b() {}\n");
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let va = wb.open_file("a.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
    let vb = wb.open_file("b.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
    wb.split_layout_mut().open_view_in_group(EditorGroupId::Primary, va);
    wb.split_layout_mut().open_view_in_group(EditorGroupId::Secondary, vb);
    wb.focus_split_group(EditorGroupId::Primary).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::new(std::cell::RefCell::new(wb)), WindowId::INVALID);
    state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;

    // Ctrl+Alt+Right focuses the opposite split group.
    let key_ev = |vk: u32, mods: u16| PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: vk, pressed: true, modifiers: mods };
    assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key_ev(0x27, 2 | 4)));
    assert_eq!(state.controller.borrow().split_layout().active_group, EditorGroupId::Secondary);

    // Move to Opposite Group moves b.rs from Secondary to Primary and collapses empty split.
    state.shell.w6.tab_menu.open_at(vb, EditorGroupId::Secondary, "b.rs", None);
    state.shell.w6.tab_menu.split_active = true;
    crate::workbench_app::messages::search_quick_open::reduce_tab_context_action(&mut state, TabContextMenuAction::MoveToOppositeGroup)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().split_layout().split_active);
    assert_eq!(state.controller.borrow().split_layout().active_group, EditorGroupId::Primary);

    // Alt+Z toggles Word Wrap and emits an Info toast.
    assert!(!state.shell.settings.word_wrap);
    assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key_ev(0x5A, 4)));
    assert!(state.shell.settings.word_wrap);
    assert_eq!(state.shell.notice.as_deref(), Some("Word Wrap: On"));
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| t.severity == ToastSeverity::Info && t.body == "Word Wrap: On"));
    assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key_ev(0x5A, 4)));
    assert!(!state.shell.settings.word_wrap);
    assert_eq!(state.shell.notice.as_deref(), Some("Word Wrap: Off"));

    // Indented wrapped continuation click with rel_x_px maps flush-left without indent skew.
    state.shell.settings.word_wrap = true;
    state.shell.viewport_width = 640.0;
    state.controller.borrow_mut().activate_view(va).unwrap_or_else(|e| panic!("{e}"));
    let docks = crate::workbench_app::shell_state::SideDockVisibility { left: state.shell.left.open, right: state.shell.right.open };
    let cols = crate::workbench_app::emit::editor_columns_for(state.shell.viewport_width, docks);
    let breaks = kode_editor::view::word_wrap::compute_word_wrap_breaks(&long, cols, 4);
    assert!(breaks.rows() >= 2 && breaks.indent_cells_of_seg(1) > 0);
    let seg1 = breaks.range_of_seg(1, long.len());
    let cell_w = state.controller.borrow().editor_row_metrics(Some(cols)).cell_width_px;
    let clicked = crate::workbench_app::input::editor::resolve_doc_byte(
        &state,
        crate::workbench_app::input::editor::EditorPointerTarget::CodeLine {
            line_number: 1,
            byte_in_line: None,
            rel_x_px: Some(cell_w * 3.0),
            seg_idx: 1,
        },
    );
    assert_eq!(clicked, Some((seg1.start + 3) as u64));
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn word_wrap_continuation_row_preserves_exact_gutter_width_and_blank_line_number() {
    use kpui::prelude::{LayoutOverrideFlags, LocalNodeKey, Px, Size, WindowId};

    let dir = temp_test_dir("wrap-gutter");
    let long = format!("{} {} {}", "alpha".repeat(14), "beta".repeat(14), "gamma".repeat(14));
    let _ = std::fs::write(dir.join("wrap.rs"), format!("{long}\n"));
    let host = RecordingA11yHost {
        viewport: Size::new(Px(900.0), Px(720.0)),
        latest_controls: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    };
    let settings = crate::workbench_app::shell_state::SettingsState {
        word_wrap: true,
        line_numbers: true,
        ..Default::default()
    };
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    {
        let mut wb = session.controller.borrow_mut();
        let _ = wb.open_file("wrap.rs").unwrap_or_else(|e| panic!("{e}"));
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let lines_root = key("kode/editor/surface").child(10);
    let row0 = kode_editor::visual_row_node_key(lines_root, 1, 0);
    let row1 = kode_editor::visual_row_node_key(lines_root, 1, 1);
    let g0 = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(row0.child(1))).unwrap_or_else(|| panic!("missing row0 gutter"));
    let g1 = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(row1.child(1))).unwrap_or_else(|| panic!("missing row1 gutter"));
    let n0 = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(row0.child(2))).unwrap_or_else(|| panic!("missing row0 numcol"));
    let n1 = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(row1.child(2))).unwrap_or_else(|| panic!("missing row1 numcol"));
    assert!(g0.flags().contains(LayoutOverrideFlags::FIXED_W) && g1.flags().contains(LayoutOverrideFlags::FIXED_W));
    assert_eq!(g0.width_px(), g1.width_px(), "wrapped continuation gutter width must match segment 0");
    assert_eq!(n0.width_px(), n1.width_px(), "wrapped continuation line_num_col width must match segment 0");
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == row0.child(2).child(1)), "segment 0 must emit line number");
    assert!(!slots.iter().any(|s| s.key == row1.child(2).child(1)), "continuation row must leave line number blank");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_active_tab_accent_bar_sits_on_bottom_edge_with_no_top_bar() {
    use crate::workbench_app::emit::editor::tabs::TAB_UNDERLINE_CHILD;
    use kpui::prelude::{Px, ScaleFactor, Size, WindowId};
    use kpui::runtime::{CommittedFrameInput, FramePipeline};

    let dir = temp_test_dir("bottom-underline");
    let _ = std::fs::write(dir.join("alpha.rs"), "pub fn a() {}\n");
    let _ = std::fs::write(dir.join("beta.rs"), "pub fn b() {}\n");
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let host = RecordingA11yHost {
        viewport,
        latest_controls: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    let (va, vb) = {
        let mut wb = session.controller.borrow_mut();
        let va = wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
        let vb = wb.open_file("beta.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
        wb.split_layout_mut().open_view_in_group(EditorGroupId::Primary, va);
        wb.split_layout_mut().open_view_in_group(EditorGroupId::Secondary, vb);
        wb.focus_split_group(EditorGroupId::Secondary).unwrap_or_else(|e| panic!("{e}"));
        (va, vb)
    };
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let scopes = session.scopes.all();
    let palette = {
        let c = state.0.controller.borrow();
        crate::workbench_app::theme::active_palette_for_state(&c, &state.0)
    };
    let input = CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        viewport,
        ScaleFactor::STANDARD_1X,
    );
    let mut pipeline = FramePipeline::default();
    let snapshot = pipeline
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot: {e}"));

    let kernel = session.runtime.kernel();
    let editor = session.scopes.editor;
    let slots = kernel.committed_scope_slots(editor).unwrap_or(&[]);
    let rect_of = |node_key: NodeKey, label: &str| {
        let idx = slots.iter().position(|s| s.key == node_key).unwrap_or_else(|| panic!("missing slot for {label}"));
        let id = kernel.committed_scope_node_id(editor, idx).unwrap_or_else(|| panic!("missing node id for {label}"));
        snapshot.snapped_bounds().iter().find(|(nid, _)| *nid == id).map(|(_, rect)| *rect).unwrap_or_else(|| panic!("missing bounds for {label}"))
    };

    for (pane_id, view_raw) in [(0_u32, va.raw()), (1_u32, vb.raw())] {
        assert!(
            !slots.iter().any(|s| s.key == pane_node_key(pane_id).child(1)),
            "pane {pane_id} must not emit a top-edge accent bar above the tabbar"
        );
        let tab_key = pane_tabbar_key(pane_id).child(1).child(view_raw);
        let tab_content = rect_of(tab_key.child(2), "tab_content");
        let accent_bar = rect_of(tab_key.child(TAB_UNDERLINE_CHILD), "tab_accent");
        let content_bottom = tab_content.origin.y.0 as f32 + tab_content.size.height.0 as f32;
        assert!(
            accent_bar.origin.y.0 as f32 >= content_bottom - 1.0,
            "pane {pane_id}: expected bottom underline (accent top={} >= content bottom={content_bottom})",
            accent_bar.origin.y.0
        );
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
