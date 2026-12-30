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

/// Verifies `< 5` line deduplication on consecutive same-file entries.
#[test]
fn nav_history_deduplicates_same_file_within_five_lines() {
    let mut nav = crate::workbench_app::tabs_state::NavigationHistory::new();
    let a = std::path::PathBuf::from("src/a.rs");
    nav.record(a.clone(), (10, 1));
    nav.record(a.clone(), (12, 3));
    nav.record(a.clone(), (14, 5));
    assert_eq!(nav.back_len(), 1, "entries within < 5 lines must coalesce");

    // 5 lines apart is distinct and kept as a new stop.
    nav.record(a.clone(), (19, 1));
    assert_eq!(nav.back_len(), 2, "entries >= 5 lines apart must stay distinct");
    assert_eq!(nav.go_back(Some((a.clone(), 19, 1))), Some((a, 14, 5)));
}

/// Verifies same-file large jump (`1 -> 80 -> back -> 1 -> forward -> 80`) and boundary notices.
#[test]
fn navigate_back_and_forward_handles_same_file_large_jump_and_boundary_notices() {
    let dir = temp_dir("same-file-jump");
    let mut src = String::new();
    for i in 1..=120 {
        src.push_str(&format!("fn line_{i}() {{}}\n"));
    }
    std::fs::write(dir.join("main.rs"), &src).expect("write main");
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("open ws: {e}"));
    let _ = wb.open_file_at("main.rs", 1, 1).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        kpui::types::WindowId::INVALID,
    );
    nav::reset_nav_order_for_test();

    // Jump from line 1 -> line 80 recording both pre-jump and post-jump locations.
    crate::workbench_app::messages::search_quick_open::record_current_nav_origin(&mut state);
    state.controller.borrow_mut().jump_to_line_col_centered(79, 0);
    crate::workbench_app::messages::search_quick_open::record_post_nav_location(&mut state);

    // Back from line 80 returns cleanly to line 1.
    assert!(nav::navigate_unified_history(&mut state, false));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 1);

    // Going back again hits oldest entry and surfaces a subtle notice without corrupting state.
    state.shell.notice = None;
    assert!(!nav::navigate_unified_history(&mut state, false));
    assert_eq!(
        state.shell.notice.as_deref(),
        Some(crate::workbench_app::i18n::tr("editor-nav-history-oldest").as_str())
    );
    assert_eq!(state.controller.borrow().cursor_line_1based(), 1);

    // Forward returns cleanly to line 80.
    assert!(nav::navigate_unified_history(&mut state, true));
    assert_eq!(state.controller.borrow().cursor_line_1based(), 80);

    // Going forward again hits newest entry and surfaces a subtle notice.
    state.shell.notice = None;
    assert!(!nav::navigate_unified_history(&mut state, true));
    assert_eq!(
        state.shell.notice.as_deref(),
        Some(crate::workbench_app::i18n::tr("editor-nav-history-newest").as_str())
    );
    assert_eq!(state.controller.borrow().cursor_line_1based(), 80);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies cross-file jump, Navigate Back, Navigate Forward, and graceful skip of deleted files.
#[test]
fn navigate_back_skips_deleted_file_and_lands_on_previous_valid_file() {
    let dir = temp_dir("deleted-file");
    let content: String = (1..=60).map(|i| format!("let v_{i} = {i};\n")).collect();
    std::fs::write(dir.join("a.rs"), &content).expect("write a");
    std::fs::write(dir.join("gone.rs"), &content).expect("write gone");
    std::fs::write(dir.join("c.rs"), &content).expect("write c");

    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("open ws: {e}"));
    let _ = wb.open_file_at("a.rs", 12, 1).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        kpui::types::WindowId::INVALID,
    );
    nav::reset_nav_order_for_test();

    // Record jump chain: a.rs:12 -> gone.rs:25 -> c.rs:40.
    crate::workbench_app::messages::search_quick_open::record_current_nav_origin(&mut state);
    let _ = state.controller.borrow_mut().open_file_at("gone.rs", 25, 1).unwrap_or_else(|e| panic!("{e}"));
    crate::workbench_app::messages::search_quick_open::record_post_nav_location(&mut state);
    let _ = state.controller.borrow_mut().open_file_at("c.rs", 40, 1).unwrap_or_else(|e| panic!("{e}"));
    crate::workbench_app::messages::search_quick_open::record_post_nav_location(&mut state);

    // Delete gone.rs from disk (and close its tab so reopen must hit disk).
    let gone_vid = state
        .controller
        .borrow()
        .registry_view_ids()
        .into_iter()
        .find(|&v| state.controller.borrow().display_path_for_view(v).as_deref() == Some("gone.rs"));
    if let Some(vid) = gone_vid {
        let _ = state.controller.borrow_mut().close_view(vid);
    }
    let _ = std::fs::remove_file(dir.join("gone.rs"));

    // Navigate Back skips deleted gone.rs cleanly and lands on a.rs:12 with no error notice.
    state.shell.notice = None;
    assert!(nav::navigate_unified_history(&mut state, false));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("a.rs")
    );
    assert_eq!(state.controller.borrow().cursor_line_1based(), 12);
    assert!(state.shell.notice.is_none(), "expected silent skip, got {:?}", state.shell.notice);

    // Navigate Forward returns cleanly to c.rs:40.
    assert!(nav::navigate_unified_history(&mut state, true));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("c.rs")
    );
    assert_eq!(state.controller.borrow().cursor_line_1based(), 40);

    let _ = std::fs::remove_dir_all(&dir);
}
