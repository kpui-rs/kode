// @author kongweiguang

//! Tests for `Shift+F6` inline tab rename validation and Windows case-only renames.

use super::*;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-tab-rename-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Validates illegal characters, reserved Windows device names, and valid filenames.
#[test]
fn validate_rename_filename_rejects_invalid_and_reserved_names() {
    assert!(validate_rename_filename("").is_err());
    assert!(validate_rename_filename("   ").is_err());
    assert!(validate_rename_filename(".").is_err());
    assert!(validate_rename_filename("..").is_err());
    assert!(validate_rename_filename("sub/file.rs").is_err());
    assert!(validate_rename_filename("sub\\file.rs").is_err());
    assert!(validate_rename_filename("CON").is_err());
    assert!(validate_rename_filename("nul.txt").is_err());
    assert_eq!(validate_rename_filename("  lib.rs  ").as_deref(), Ok("lib.rs"));
}

/// Verifies normal renames, conflict rejection, and case-only renames via temp hop.
#[test]
fn rename_file_preserving_case_handles_conflict_and_case_change() {
    let dir = temp_dir("case");
    let alpha = dir.join("alpha.rs");
    let beta = dir.join("beta.rs");
    std::fs::write(&alpha, b"fn a() {}").expect("write alpha");
    std::fs::write(&beta, b"fn b() {}").expect("write beta");

    // Distinct existing file is rejected without overwriting.
    assert!(rename_file_preserving_case(&alpha, &beta).is_err());
    assert_eq!(std::fs::read(&alpha).expect("alpha intact"), b"fn a() {}");

    // Case-only rename succeeds via temporary intermediate sibling.
    let upper = dir.join("Alpha.rs");
    assert!(rename_file_preserving_case(&alpha, &upper).is_ok());
    let entries: Vec<String> = std::fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(|e| e.ok().map(|x| x.file_name().to_string_lossy().into_owned()))
        .collect();
    assert!(entries.iter().any(|name| name == "Alpha.rs"));
    assert_eq!(std::fs::read(&upper).expect("read Alpha"), b"fn a() {}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies middle-click closes unpinned tabs while preserving pinned tabs.
#[test]
fn middle_click_close_closes_unpinned_and_protects_pinned_tab() {
    let dir = temp_dir("midclick");
    std::fs::write(dir.join("a.rs"), b"fn a() {}").expect("write a");
    std::fs::write(dir.join("b.rs"), b"fn b() {}").expect("write b");
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("open ws failed: {e}"));
    let _ = wb.open_file("a.rs").unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.open_file("b.rs").unwrap_or_else(|e| panic!("{e}"));
    let ids = wb.live_tab_view_ids();
    assert!(ids.len() >= 2, "expected at least 2 tabs, got {ids:?}");
    let before = ids.len();
    let pinned = ids[0];
    let victim = ids[1];
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        kpui::types::WindowId::INVALID,
    );

    // Pinned tab ignores middle-click close.
    state.shell.w6.tabs_ui.toggle_pin(pinned);
    assert!(!handle_middle_click_close(&mut state, ViewId::new(pinned)));
    assert_eq!(state.controller.borrow().live_tab_view_ids().len(), before);

    // Unpinned tab closes on middle-click.
    assert!(handle_middle_click_close(&mut state, ViewId::new(victim)));
    let remaining = state.controller.borrow().live_tab_view_ids();
    assert_eq!(remaining.len(), before - 1);
    assert!(remaining.contains(&pinned));
    assert!(!remaining.contains(&victim));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies unified navigation traverses both Quick Open and LSP jumps restoring `scroll_line`.
#[test]
fn nav_history_unifies_quick_open_and_lsp_jumps_with_scroll_line() {
    let dir = temp_dir("unified-nav");
    let mut long_a = String::new();
    for i in 1..=80 {
        long_a.push_str(&format!("fn a_{i}() {{}}\n"));
    }
    let mut long_b = String::new();
    for i in 1..=80 {
        long_b.push_str(&format!("fn b_{i}() {{}}\n"));
    }
    std::fs::write(dir.join("a.rs"), &long_a).expect("write a");
    std::fs::write(dir.join("b.rs"), &long_b).expect("write b");

    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("open ws: {e}"));
    let _ = wb.open_file_at("a.rs", 20, 1).unwrap_or_else(|e| panic!("{e}"));
    wb.restore_lsp_scroll_line(14);
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        kpui::types::WindowId::INVALID,
    );

    // Jump 1: Quick Open records origin A (line 20, scroll 14) -> open B at line 30.
    let origin_a = kode_lsp::NavLocation::new("a.rs", 20, 1);
    state.lsp_bridge.remember_origin_scroll(origin_a, 14);
    crate::workbench_app::messages::search_quick_open::record_current_nav_origin(&mut state);
    {
        let mut c = state.controller.borrow_mut();
        let _ = c.open_file_at("b.rs", 30, 1).unwrap_or_else(|e| panic!("{e}"));
        c.restore_lsp_scroll_line(22);
    }

    // Jump 2: LSP jump from B (line 30, scroll 22) -> A (line 50).
    let origin_b = kode_lsp::NavLocation::new("b.rs", 30, 1);
    let target_a2 = kode_lsp::NavLocation::new("a.rs", 50, 1);
    state.lsp_bridge.remember_origin_scroll(origin_b.clone(), 22);
    let _ = state.lsp_bridge.record_navigation_jump(origin_b, target_a2);
    {
        let mut c = state.controller.borrow_mut();
        let _ = c.open_file_at("a.rs", 50, 1).unwrap_or_else(|e| panic!("{e}"));
    }

    // Reset unified nav LIFO order before running deterministic back/forward sequence.
    nav::reset_nav_order_for_test();
    // First Alt+Left returns from LSP jump to B with scroll_line 22 restored.
    assert!(nav::navigate_unified_history(&mut state, false));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("b.rs")
    );
    assert_eq!(state.controller.borrow().active_view_state().scroll_line, 22);

    // Second Alt+Left traverses Quick Open history back to A with scroll_line 14 restored.
    assert!(nav::navigate_unified_history(&mut state, false));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("a.rs")
    );
    assert_eq!(state.controller.borrow().active_view_state().scroll_line, 14);

    // First Alt+Right restores B again in exact LIFO reverse order, then second restores A:50.
    assert!(nav::navigate_unified_history(&mut state, true));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("b.rs")
    );
    assert!(nav::navigate_unified_history(&mut state, true));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("a.rs")
    );
    assert_eq!(
        state
            .controller
            .borrow()
            .active_nav_location()
            .map(|(_, l, _)| l),
        Some(50)
    );

    // Unit check for UnifiedNavigationHistory stack invariants.
    let mut stack = nav::UnifiedNavigationHistory::new();
    stack.push(nav::UnifiedNavEntry::new("a.rs", 10, 2, 7));
    stack.push(nav::UnifiedNavEntry::new("b.rs", 25, 4, 19));
    let back = stack
        .go_back(Some(nav::UnifiedNavEntry::new("c.rs", 1, 1, 0)))
        .expect("back frame");
    assert_eq!(back.scroll_line, 19);
    assert_eq!(stack.forward_len(), 1);
    assert_eq!(stack.back_len(), 1);
    let fwd = stack
        .go_forward(Some(nav::UnifiedNavEntry::new("b.rs", 25, 4, 19)))
        .expect("forward frame");
    assert_eq!(fwd.path, std::path::PathBuf::from("c.rs"));

    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies Shift+F6 uses rename-symbol focus gating when editor is focused.
#[test]
fn shift_f6_routes_to_symbol_rename_when_editor_focused() {
    let dir = temp_dir("shift-f6");
    std::fs::write(dir.join("main.rs"), "fn alpha() {}\n").expect("write main");
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("open ws: {e}"));
    let _ = wb.open_file("main.rs").unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        kpui::types::WindowId::INVALID,
    );
    state.shell.active_input = ActiveInput::Editor;
    state.shell.w6.explorer_tree_focused = false;
    assert!(nav::editor_has_rename_focus(&state));

    // When Explorer tree has focus, file rename must stay active instead of symbol rename.
    state.shell.w6.explorer_tree_focused = true;
    assert!(!nav::editor_has_rename_focus(&state));

    let _ = std::fs::remove_dir_all(&dir);
}
