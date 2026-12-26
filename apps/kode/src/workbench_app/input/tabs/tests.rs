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
