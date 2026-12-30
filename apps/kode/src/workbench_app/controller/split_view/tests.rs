// @author kongweiguang
//! Regression tests for split view isolation, shared-buffer sync, axes, and independent scrolling.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::prelude::{Px, Size};

use super::*;

fn snapshot_tabs(wb: &KodeWorkbench) -> Vec<TabView> {
    let active = wb.registry.active_view();
    let mut tabs = Vec::new();
    for doc in wb.registry.documents() {
        for view_id in wb.registry.views_for_document(doc.document_id()) {
            let path = doc.display_path();
            let label = Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path)
                .to_owned();
            tabs.push(TabView {
                view_id,
                label,
                path: path.to_owned(),
                active: Some(view_id) == active,
                dirty: doc.buffer().is_dirty(),
                markdown: false,
            });
        }
    }
    tabs
}

fn temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-dd07-{label}-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn primary_pane_keeps_file_a_when_secondary_focuses_and_edits_file_b() {
    let dir = temp_dir("isolation");
    let _ = fs::write(dir.join("a.rs"), "fn alpha() { let a = 1; }\n");
    let _ = fs::write(dir.join("b.rs"), "fn beta() { let b = 2; }\n");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("a.rs").unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("b.rs").unwrap_or_else(|e| panic!("{e}"));
    let tabs = snapshot_tabs(&wb);
    let view_a = tabs
        .iter()
        .find(|t| t.path == "a.rs")
        .map(|t| t.view_id)
        .unwrap_or_else(|| panic!("missing a.rs tab"));
    let view_b = tabs
        .iter()
        .find(|t| t.path == "b.rs")
        .map(|t| t.view_id)
        .unwrap_or_else(|| panic!("missing b.rs tab"));
    wb.w8.split.open_view_in_group(EditorGroupId::Primary, view_a);
    wb.w8.split.open_view_in_group(EditorGroupId::Secondary, view_b);
    wb.focus_split_group(EditorGroupId::Secondary)
        .unwrap_or_else(|e| panic!("{e}"));
    let sec = wb
        .build_secondary_pane_view(
            Size::new(Px(1280.0), Px(820.0)),
            DrawerMode::Hidden,
            false,
            &tabs,
        )
        .unwrap_or_else(|| panic!("expected split view snapshot"));
    assert_eq!(sec.active_group, EditorGroupId::Secondary);
    assert_eq!(sec.primary.active_path, "a.rs");
    assert_eq!(sec.secondary_active_path, "b.rs");
    assert!(
        sec.primary.lines.iter().any(|l| l.text.contains("alpha")),
        "primary pane must still project file A when secondary is focused"
    );
    assert!(
        sec.primary.lines.iter().all(|l| !l.text.contains("beta")),
        "secondary file B must never bleed into primary pane"
    );
    assert!(
        sec.secondary_lines.iter().any(|l| l.text.contains("beta")),
        "secondary pane must project file B"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn same_file_split_shares_buffer_with_independent_scroll_and_vertical_axis() {
    let dir = temp_dir("shared");
    let mut content = String::new();
    for i in 1..=60 {
        content.push_str(&format!("let line_{i} = {i};\n"));
    }
    let _ = fs::write(dir.join("shared.rs"), &content);
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("shared.rs").unwrap_or_else(|e| panic!("{e}"));
    let primary_vid = wb.active_view_id().unwrap_or_else(|| panic!("missing view"));
    wb.w8.split.open_view_in_group(EditorGroupId::Primary, primary_vid);

    wb.split_down().unwrap_or_else(|e| panic!("{e}"));
    assert!(wb.w8.split.split_active);
    assert_eq!(wb.w8.split.axis(), SplitAxisKind::Vertical);
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Secondary);

    // Scroll Secondary independently without affecting Primary or stealing focus.
    assert!(wb.scroll_pane_by_lines(EditorGroupId::Secondary, 20.0, 10));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Secondary);
    let tabs = snapshot_tabs(&wb);
    let sec = wb
        .build_secondary_pane_view(
            Size::new(Px(1280.0), Px(820.0)),
            DrawerMode::Hidden,
            false,
            &tabs,
        )
        .unwrap_or_else(|| panic!("expected split view"));
    assert_eq!(sec.primary.scroll_line, 0);
    assert_eq!(sec.secondary_scroll_line, 20);
    assert_eq!(sec.axis, SplitAxisKind::Vertical);

    // Hover-wheel over Primary scrolls only Primary without changing focus from Secondary.
    assert!(wb.scroll_pane_by_lines(EditorGroupId::Primary, 5.0, 10));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Secondary);
    assert_eq!(wb.view_states.get(&primary_vid).map(|v| v.scroll_line), Some(5));

    // Edit in Secondary: shared DocumentRegistry buffer reflects the edit in Primary immediately.
    wb.place_cursor_at_byte(0, false);
    wb.insert_text_at_cursor("// synced\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let sec_after = wb
        .build_secondary_pane_view(
            Size::new(Px(1280.0), Px(820.0)),
            DrawerMode::Hidden,
            false,
            &tabs,
        )
        .unwrap_or_else(|| panic!("expected split view"));
    assert_eq!(sec_after.primary.doc_rev, sec_after.secondary_doc_rev);
    assert!(wb.set_split_ratio_for_span(0.05, 800.0) >= 0.19);
    assert!((wb.reset_split_ratio() - 0.5).abs() < 1e-4);

    // Focus cycle and move/close collapse cleanly.
    wb.focus_next_pane().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Primary);
    assert!(!wb.visible_line_numbers_for_group(EditorGroupId::Primary).is_empty());
    let primary_view = wb
        .w8.split
        .active_view_in(EditorGroupId::Primary)
        .unwrap_or_else(|| panic!("missing primary view"));
    assert!(wb.line_byte_range_for_specific_view(primary_view, 1).is_some());
    assert_eq!(
        wb.line_scroll_byte_offset_for_specific_view(primary_view, 1),
        Some(0)
    );
    wb.focus_prev_pane().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Secondary);
    wb.move_active_tab_to_other_pane()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Primary);
    wb.close_split().unwrap_or_else(|e| panic!("{e}"));
    assert!(!wb.w8.split.split_active);
    wb.split_right().unwrap_or_else(|e| panic!("{e}"));
    assert!(wb.w8.split.split_active);
    assert_eq!(wb.w8.split.axis(), SplitAxisKind::Horizontal);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn split_then_open_beta_routes_into_focused_secondary_and_keeps_primary_isolated() {
    let dir = temp_dir("open-beta-split");
    let _ = fs::write(dir.join("alpha.rs"), "fn alpha() { let a = 1; }\n");
    let _ = fs::write(dir.join("beta.rs"), "fn beta() { let b = 2; }\n");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("{e}"));
    wb.open_active_in_secondary_split()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(wb.w8.split.split_active);
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Secondary);

    // Same file split side by side keeps clean `alpha.rs` tab labels in both panes (no ` · 2`).
    let tabs_same = snapshot_tabs(&wb);
    let sec_same = wb
        .build_secondary_pane_view(
            Size::new(Px(1280.0), Px(820.0)),
            DrawerMode::Hidden,
            false,
            &tabs_same,
        )
        .unwrap_or_else(|| panic!("expected split view after splitting alpha.rs"));
    assert_eq!(sec_same.primary.tabs.last().map(|t| t.label.as_str()), Some("alpha.rs"));
    assert_eq!(sec_same.secondary_tabs.last().map(|t| t.label.as_str()), Some("alpha.rs"));

    // Opening beta.rs while Right pane is focused routes beta.rs into Right only.
    let _ = wb.open_file("beta.rs").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Secondary);
    assert_eq!(wb.active_display_path().as_deref(), Some("beta.rs"));
    let tabs = snapshot_tabs(&wb);
    let sec = wb
        .build_secondary_pane_view(
            Size::new(Px(1280.0), Px(820.0)),
            DrawerMode::Hidden,
            false,
            &tabs,
        )
        .unwrap_or_else(|| panic!("expected split view after opening beta.rs"));
    assert_eq!(sec.primary.active_path, "alpha.rs");
    assert_eq!(sec.secondary_active_path, "beta.rs");
    assert!(sec.primary.lines.iter().any(|l| l.text.contains("fn alpha")));
    assert!(sec.primary.lines.iter().all(|l| !l.text.contains("fn beta")));
    assert!(sec.secondary_lines.iter().any(|l| l.text.contains("fn beta")));
    assert!(sec.secondary_lines.iter().all(|l| !l.text.contains("fn alpha")));

    // Typing in the focused Right pane edits ONLY beta.rs.
    wb.place_cursor_at_byte(0, false);
    wb.insert_text_at_cursor("// right-only\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let tabs_after = snapshot_tabs(&wb);
    let sec_after = wb
        .build_secondary_pane_view(
            Size::new(Px(1280.0), Px(820.0)),
            DrawerMode::Hidden,
            false,
            &tabs_after,
        )
        .unwrap_or_else(|| panic!("expected split view after edit"));
    assert!(sec_after.secondary_lines.iter().any(|l| l.text.contains("right-only")));
    assert!(sec_after.primary.lines.iter().all(|l| !l.text.contains("right-only")));

    // Re-opening alpha.rs while Secondary already owns a view of alpha.rs keeps focus in Secondary.
    let _ = wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Secondary);
    assert_eq!(wb.active_display_path().as_deref(), Some("alpha.rs"));

    // Clicking Primary focuses Primary cleanly.
    wb.focus_split_group(EditorGroupId::Primary)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.w8.split.active_group, EditorGroupId::Primary);
    assert_eq!(wb.active_display_path().as_deref(), Some("alpha.rs"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_open_in_split_pane_preserves_split_and_routes_to_secondary() {
    let dir = temp_dir("async-split");
    let _ = fs::write(dir.join("alpha.rs"), "fn alpha() {}\n");
    let _ = fs::write(dir.join("big.txt"), "BIG_PAYLOAD_LINE_1\nBIG_PAYLOAD_LINE_2\n");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("{e}"));
    wb.open_active_in_secondary_split()
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file_async("big.txt").unwrap_or_else(|e| panic!("{e}"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut completed = false;
    while std::time::Instant::now() < deadline {
        if wb.poll_async_opens() {
            completed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(completed, "async open did not complete in split mode");
    assert!(wb.w8.split.split_active, "async open must not collapse active split");
    let tabs = snapshot_tabs(&wb);
    let sec = wb
        .build_secondary_pane_view(
            Size::new(Px(1280.0), Px(820.0)),
            DrawerMode::Hidden,
            false,
            &tabs,
        )
        .unwrap_or_else(|| panic!("expected split view after async open"));
    assert_eq!(sec.primary.active_path, "alpha.rs");
    assert_eq!(sec.secondary_active_path, "big.txt");
    assert!(sec.secondary_lines.iter().any(|l| l.text.contains("BIG_PAYLOAD_LINE_1")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tab_context_split_down_emits_flex_col_and_split_right_emits_flex_row() {
    use crate::workbench_app::emit::editor::tab_menu::TabContextMenuAction;
    use crate::workbench_app::messages::search_quick_open::reduce_tab_context_action;
    use kpui::prelude::{DisplayMode, HeadlessHost, WindowId};

    let dir = temp_dir("split-axis-emit");
    let _ = fs::write(dir.join("main.rs"), "fn main() { println!(\"hi\"); }\n");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let view_id = {
        let mut wb = session.controller.borrow_mut();
        wb.open_file("main.rs").unwrap_or_else(|e| panic!("{e}"))
    }
    .view_id();
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        session.controller.clone(),
        WindowId::INVALID,
    );
    state.shell.w6.tab_menu.open_at(
        view_id,
        EditorGroupId::Primary,
        "main.rs".to_owned(),
        Some((200.0, 60.0)),
    );
    reduce_tab_context_action(&mut state, TabContextMenuAction::SplitDown)
        .unwrap_or_else(|e| panic!("SplitDown failed: {e}"));
    assert_eq!(session.controller.borrow().w8.split.axis(), SplitAxisKind::Vertical);
    assert_split_layout(&mut session.runtime, session.scopes.editor, DisplayMode::FlexCol);

    state.shell.w6.tab_menu.open_at(
        view_id,
        EditorGroupId::Primary,
        "main.rs".to_owned(),
        Some((200.0, 60.0)),
    );
    reduce_tab_context_action(&mut state, TabContextMenuAction::OpenInSecondarySplit)
        .unwrap_or_else(|e| panic!("OpenInSecondarySplit failed: {e}"));
    assert_eq!(session.controller.borrow().w8.split.axis(), SplitAxisKind::Horizontal);
    assert_split_layout(&mut session.runtime, session.scopes.editor, DisplayMode::FlexRow);

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

fn assert_split_layout<H: kpui::host::RuntimeHost>(
    runtime: &mut kpui::runtime::AppRuntime<crate::workbench_app::WorkbenchApp, H>,
    editor_scope: kpui::types::ScopeId,
    expected: kpui::prelude::DisplayMode,
) {
    use kpui::prelude::{DisplayMode, LayoutOverrideFlags, LocalNodeKey};
    let root_key = crate::workbench_app::emit::common::key("kode/editor/split/root");
    let divider_key = crate::workbench_app::emit::common::key("kode/editor/split-divider");
    let primary_key = crate::workbench_app::emit::common::key("kode/editor/split/primary");
    let secondary_key = crate::workbench_app::emit::common::key("kode/editor/split/secondary");
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    let slots = runtime
        .kernel()
        .committed_scope_slots(editor_scope)
        .unwrap_or_else(|| panic!("missing editor scope slots"));
    let root_slot = slots.iter().find(|s| s.key == root_key).unwrap_or_else(|| panic!("missing root"));
    let div_slot = slots.iter().find(|s| s.key == divider_key).unwrap_or_else(|| panic!("missing divider"));
    let p_ov = runtime.kernel().committed_layout_override(editor_scope, LocalNodeKey::semantic(primary_key));
    let s_ov = runtime.kernel().committed_layout_override(editor_scope, LocalNodeKey::semantic(secondary_key));
    let root_style = runtime.style_table().get(root_slot.style).unwrap_or_else(|e| panic!("{e}"));
    let div_style = runtime.style_table().get(div_slot.style).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(root_style.layout().display(), expected);
    let tabbars: Vec<_> = runtime
        .frame_plan()
        .quads()
        .iter()
        .filter(|q| {
            q.bg_color_a == crate::workbench_app::theme::DARK.dock.0
                && q.border_widths_q2[2] > 0
                && (q.bounds[3] - crate::workbench_app::tabs_state::TAB_HEIGHT).abs() < 1.5
                && q.bounds[2] > 200.0
                && q.bounds[0] >= 40.0
                && q.bounds[1] >= 30.0
        })
        .collect();
    if expected == DisplayMode::FlexCol {
        assert_eq!(div_style.layout().height(), kpui::prelude::Sizing::Fixed(Px(1.0)));
        assert!(
            p_ov.is_some_and(|o| o.flags().contains(LayoutOverrideFlags::FIXED_H))
                && s_ov.is_some_and(|o| o.flags().contains(LayoutOverrideFlags::FIXED_H)),
            "SplitDown panes must constrain height: p={p_ov:?} s={s_ov:?}"
        );
        assert!(
            tabbars.len() >= 2 && (tabbars[1].bounds[1] - tabbars[0].bounds[1]).abs() > 100.0,
            "SplitDown must stack panes vertically: {tabbars:?}"
        );
    } else {
        assert_eq!(div_style.layout().width(), kpui::prelude::Sizing::Fixed(Px(1.0)));
        assert!(
            p_ov.is_some_and(|o| o.flags().contains(LayoutOverrideFlags::FIXED_W))
                && s_ov.is_some_and(|o| o.flags().contains(LayoutOverrideFlags::FIXED_W)),
            "SplitRight panes must constrain width: p={p_ov:?} s={s_ov:?}"
        );
        assert!(
            tabbars.len() >= 2 && (tabbars[1].bounds[0] - tabbars[0].bounds[0]).abs() > 100.0,
            "SplitRight must place panes side-by-side: {tabbars:?}"
        );
    }
}

#[test]
fn live_font_tier_13px_fills_editor_and_split_panes_without_bottom_void() {
    let dir = temp_dir("font13-fill");
    let mut content = String::new();
    for i in 1..=200 {
        content.push_str(&format!("fn item_{i:04}(x: u32) -> u32 {{ x + {i} }}\n"));
    }
    let _ = fs::write(dir.join("perf.rs"), &content);
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("perf.rs").unwrap_or_else(|e| panic!("{e}"));
    let primary_vid = wb.active_view_id().unwrap_or_else(|| panic!("missing view"));
    wb.w8.split.open_view_in_group(EditorGroupId::Primary, primary_vid);
    wb.split_right().unwrap_or_else(|e| panic!("{e}"));

    let mut shell = crate::workbench_app::shell_state::ShellState::default();
    shell.settings.font_size = 13;
    let row_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(13));
    assert_eq!(row_h, 20.0);
    wb.set_editor_row_height_px(row_h);
    wb.pane_heights.editor_surface_px = Some(740.0);
    let params = crate::workbench_app::controller::RegionFrameParams {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        docks: crate::workbench_app::shell_state::SideDockVisibility {
            left: true,
            right: false,
        },
        drawer: DrawerMode::Hidden,
        diff_toolbar: false,
        term_rows: 0,
        overlay_needs_folding: false,
        shell: &shell,
    };
    let view = wb.build_editor_area_view(&params);
    assert!(
        (view.editor_lines.len() as f32) * row_h >= 740.0,
        "primary editor void: {} * {row_h} < 740",
        view.editor_lines.len()
    );
    let sec = view
        .split_secondary
        .as_ref()
        .unwrap_or_else(|| panic!("missing split secondary"));
    assert!(
        (sec.primary.lines.len() as f32) * row_h >= 740.0,
        "split primary void: {} * {row_h} < 740",
        sec.primary.lines.len()
    );
    assert!(
        (sec.secondary_lines.len() as f32) * row_h >= 740.0,
        "split secondary void: {} * {row_h} < 740",
        sec.secondary_lines.len()
    );

    // Scrolling past EOF must clamp cleanly without overshoot and keep the last line reachable.
    let visible = wb
        .pane_heights
        .editor_visible_lines_with_row_height(820.0, DrawerMode::Hidden, false, row_h);
    wb.set_viewport_metrics(visible, 120);
    let total = wb.active_display_row_count();
    wb.scroll_active_to_top_px(10_000_000.0, visible);
    let at_eof = wb.active_view_state();
    assert!(at_eof.scroll_line < total);
    let eof_view = wb.build_editor_area_view(&params);
    assert_eq!(eof_view.editor_lines.last().map(|l| l.number), Some(total));
    let _ = fs::remove_dir_all(&dir);
}
