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
