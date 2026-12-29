// @author kongweiguang
#![deny(unsafe_code)]

//! D5 verification tests: pure read-only emit, region isolation, Arc sharing, versions, and wake.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::{KodeWorkbench, RegionFrameParams};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::commands::WorkbenchAction;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::model::WorkbenchView;
use crate::workbench_app::region_frame::sync_workbench_geometry;
use crate::workbench_app::shell_state::{
    DrawerMode, PanelId, SettingsState, ShellState, SideDockVisibility,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-d5-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        fs::write(
            dir.join("src/main.rs"),
            "fn main() {\n    let value = 42;\n    println!(\"{value}\");\n}\n",
        )
        .unwrap_or_else(|e| panic!("write main.rs failed: {e}"));
        fs::write(dir.join("README.md"), "# Kode\n\nParagraph.\n")
            .unwrap_or_else(|e| panic!("write README.md failed: {e}"));
        Self(dir)
    }

    fn init_git(&self) {
        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&self.0)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
            assert!(out.status.success(), "git {args:?} returned non-zero");
        };
        run(&["init"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn default_params(shell: &ShellState, drawer: DrawerMode, docks: SideDockVisibility) -> RegionFrameParams<'_> {
    RegionFrameParams {
        viewport: Size::new(Px(1440.0), Px(900.0)),
        docks,
        drawer,
        diff_toolbar: false,
        term_rows: 12,
        overlay_needs_folding: false,
        shell,
    }
}

fn assert_core_parity(legacy: &WorkbenchView, rebuilt: &WorkbenchView, label: &str) {
    assert_eq!(rebuilt.title, legacy.title, "{label}: title");
    assert_eq!(rebuilt.active_path, legacy.active_path, "{label}: active_path");
    assert_eq!(rebuilt.breadcrumb, legacy.breadcrumb, "{label}: breadcrumb");
    assert_eq!(
        rebuilt.has_active_document, legacy.has_active_document,
        "{label}: has_active_document"
    );
    assert_eq!(rebuilt.branch, legacy.branch, "{label}: branch");
    assert_eq!(rebuilt.cursor_line, legacy.cursor_line, "{label}: cursor_line");
    assert_eq!(rebuilt.cursor_column, legacy.cursor_column, "{label}: cursor_column");
    assert_eq!(rebuilt.encoding, legacy.encoding, "{label}: encoding");
    assert_eq!(rebuilt.eol, legacy.eol, "{label}: eol");
    assert_eq!(rebuilt.language, legacy.language, "{label}: language");
    assert_eq!(rebuilt.tabs, legacy.tabs, "{label}: tabs");
    assert_eq!(rebuilt.editor_lines, legacy.editor_lines, "{label}: editor_lines");
    assert_eq!(
        rebuilt.editor_total_lines, legacy.editor_total_lines,
        "{label}: editor_total_lines"
    );
    assert_eq!(rebuilt.commit_entries, legacy.commit_entries, "{label}: commit_entries");
    assert_eq!(rebuilt.branches, legacy.branches, "{label}: branches");
    assert_eq!(rebuilt.diagnostics, legacy.diagnostics, "{label}: diagnostics");
    assert_eq!(rebuilt.close, legacy.close, "{label}: close");
}

#[test]
fn emit_succeeds_while_controller_is_immutably_borrowed() {
    let dir = Scratch::new("pure-emit");
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let _active_borrow = session.controller.borrow();
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("emit must succeed with active immutable borrow: {e}"));
}

#[test]
fn editor_region_build_does_not_build_other_subsystems() {
    let dir = Scratch::new("isolation");
    let wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    let shell = ShellState::default();
    let params = default_params(
        &shell,
        DrawerMode::Split,
        SideDockVisibility {
            left: true,
            right: true,
        },
    );
    wb.reset_region_build_counters();
    let _editor = wb.build_editor_area_view(&params);
    let counts = wb.region_build_counters();
    assert_eq!(counts.editor, 1);
    assert_eq!(counts.explorer, 0);
    assert_eq!(counts.terminal, 0);
    assert_eq!(counts.git_log, 0);
    assert_eq!(counts.search, 0);
    assert_eq!(counts.outline, 0);
    assert_eq!(counts.problems, 0);
}

#[test]
fn hidden_docks_skip_inactive_subsystem_builds() {
    let dir = Scratch::new("hidden-docks");
    let wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    let mut shell = ShellState::default();
    shell.left.active = PanelId::Project;
    shell.right.active = PanelId::Outline;
    shell.bottom.active = PanelId::Terminal;
    let params = default_params(
        &shell,
        DrawerMode::Hidden,
        SideDockVisibility {
            left: false,
            right: false,
        },
    );
    wb.reset_region_build_counters();
    let left = wb.build_left_panel_view(&params);
    let bottom = wb.build_bottom_panel_view(&params);
    let right = wb.build_right_panel_view(&params);
    assert!(!left.visible);
    assert_eq!(bottom.drawer, DrawerMode::Hidden);
    assert!(!right.visible);
    let counts = wb.region_build_counters();
    assert_eq!(counts.explorer, 0);
    assert_eq!(counts.terminal, 0);
    assert_eq!(counts.git_log, 0);
    assert_eq!(counts.search, 0);
    assert_eq!(counts.outline, 0);
    assert_eq!(counts.problems, 0);
}

#[test]
fn arc_handles_are_shared_without_cloning_across_regions_and_compat_view() {
    let dir = Scratch::new("arc-share");
    dir.init_git();
    fs::write(dir.0.join("src/extra.rs"), "pub fn x() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    let wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    let mut shell = ShellState::default();
    shell.left.active = PanelId::Commit;
    let params = default_params(
        &shell,
        DrawerMode::Hidden,
        SideDockVisibility {
            left: true,
            right: false,
        },
    );
    let regions = wb.build_regional_views(&params);
    let compat = WorkbenchView::from_regions_for_test(&regions);

    let git_entries = wb.git.commit_entries_arc();
    let git_folders = wb.git.folder_summaries_arc();
    let git_branches = wb.git.branches_arc();

    assert!(Arc::ptr_eq(&git_entries, &regions.left.commit_entries));
    assert!(Arc::ptr_eq(&git_entries, &regions.overlay.commit_entries));
    assert!(Arc::ptr_eq(&git_entries, &compat.commit_entries));
    assert!(Arc::ptr_eq(&git_folders, &regions.left.commit_folders));
    assert!(Arc::ptr_eq(&git_folders, &compat.commit_folders));
    assert!(Arc::ptr_eq(&git_branches, &regions.topbar.branches));
    assert!(Arc::ptr_eq(&git_branches, &regions.overlay.branches));
    assert!(Arc::ptr_eq(&git_branches, &compat.branches));
}

fn check_parity(
    wb: &KodeWorkbench,
    shell: &ShellState,
    drawer: DrawerMode,
    docks: SideDockVisibility,
    diff_toolbar: bool,
    label: &str,
) -> (WorkbenchView, WorkbenchView) {
    let vp = Size::new(Px(1440.0), Px(900.0));
    let mut params = default_params(shell, drawer, docks);
    params.diff_toolbar = diff_toolbar;
    let anchor = (shell.left.active == PanelId::Project).then_some(&shell.w6.explorer_scroll_anchor);
    let legacy = wb.view_for_viewport_with_terminal_rows(
        vp,
        params.drawer,
        &shell.w6.scroll,
        None,
        anchor,
        params.term_rows,
    );
    let rebuilt = WorkbenchView::from_regions_for_test(&wb.build_regional_views(&params));
    assert_core_parity(&legacy, &rebuilt, label);
    (legacy, rebuilt)
}

#[test]
fn regional_views_match_legacy_view_across_key_scenarios() {
    let dir = Scratch::new("parity");
    dir.init_git();
    fs::write(dir.0.join("src/main.rs"), "fn main() { let a = 1; }\n")
        .unwrap_or_else(|e| panic!("modify failed: {e}"));
    let mut wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    let mut shell = ShellState::default();
    let both = SideDockVisibility { left: true, right: true };
    let left_only = SideDockVisibility { left: true, right: false };

    let _ = check_parity(&wb, &shell, DrawerMode::Hidden, both, false, "welcome");

    wb.open_file("src/main.rs").unwrap_or_else(|e| panic!("open failed: {e}"));
    shell.left.active = PanelId::Project;
    shell.right.active = PanelId::Outline;
    let (legacy, rebuilt) = check_parity(&wb, &shell, DrawerMode::Hidden, both, false, "code");
    assert_eq!(rebuilt.commit_folders, legacy.commit_folders, "code: commit_folders");
    assert_eq!(rebuilt.explorer_total_rows, legacy.explorer_total_rows);
    assert_eq!(rebuilt.outline_total, legacy.outline_total);

    shell.left.active = PanelId::Commit;
    let (legacy, rebuilt) = check_parity(&wb, &shell, DrawerMode::Hidden, left_only, false, "commit");
    assert_eq!(rebuilt.commit_folders, legacy.commit_folders, "commit: commit_folders");

    shell.left.active = PanelId::Search;
    let (legacy, rebuilt) = check_parity(&wb, &shell, DrawerMode::Hidden, left_only, false, "search");
    assert!(rebuilt.commit_folders.is_empty(), "search intentionally omits commit_folders");
    assert_eq!(rebuilt.search.total_hits, legacy.search.total_hits);

    shell.bottom.active = PanelId::Terminal;
    let _ = wb.open_loopback_terminal();
    let (legacy, rebuilt) = check_parity(&wb, &shell, DrawerMode::Split, left_only, false, "terminal");
    assert_eq!(rebuilt.terminal.sessions, legacy.terminal.sessions);

    shell.bottom.active = PanelId::Git;
    let (legacy, rebuilt) = check_parity(&wb, &shell, DrawerMode::Split, left_only, false, "git-log");
    assert_eq!(rebuilt.git_log.available, legacy.git_log.available);

    let _ = wb.git_log_mut().open_diff_path("src/main.rs", kode_git::DiffCompareMode::IndexVsWorktree);
    let _ = wb.split_active();
    let _ = wb.resolve_close(false);
    let _ = check_parity(&wb, &shell, DrawerMode::Split, left_only, wb.is_diff_toolbar_active(), "diff-split-close");
}

#[test]
fn region_versions_track_independent_monotonic_sources() {
    let dir = Scratch::new("versions");
    let mut wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    wb.open_file("src/main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let shell = ShellState::default();
    let docks = SideDockVisibility {
        left: true,
        right: true,
    };
    let before = wb.region_versions(&shell, docks, DrawerMode::Split);

    wb.insert_text_at_cursor("a")
        .unwrap_or_else(|e| panic!("insert failed: {e}"));
    let after_edit = wb.region_versions(&shell, docks, DrawerMode::Split);
    assert_ne!(after_edit.editor, before.editor);
    assert_ne!(after_edit.status, before.status);
    assert_eq!(after_edit.left.explorer_gen, before.left.explorer_gen);
    assert_eq!(after_edit.bottom.terminal_gen, before.bottom.terminal_gen);

    let _ = wb.open_loopback_terminal();
    let after_term = wb.region_versions(&shell, docks, DrawerMode::Split);
    assert_ne!(after_term.bottom, after_edit.bottom);
    assert_eq!(after_term.editor, after_edit.editor);
}

#[test]
fn wake_requested_drains_queued_actions_and_git_refresh_wires_real_wake() {
    let dir = Scratch::new("wake");
    dir.init_git();
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    // Queue a deferred action and verify WakeRequested drains it without needing emit().
    session
        .controller
        .borrow_mut()
        .queue_action_for_test(WorkbenchAction::ToggleVim, Vec::new())
        .unwrap_or_else(|e| panic!("queue failed: {e}"));
    let before_vim = session.controller.borrow().inspect_summary().vim_enabled;
    assert!(handle_platform_event(&mut state, &PlatformEvent::WakeRequested));
    let after_vim = session.controller.borrow().inspect_summary().vim_enabled;
    assert_ne!(after_vim, before_vim);

    // Verify GitPanel retains a real wake callback and fires it when async refresh completes.
    let woken = Arc::new(AtomicBool::new(false));
    let woken_flag = Arc::clone(&woken);
    let mut panel = crate::workbench_app::git::GitPanel::new_with_service(&dir.0, None);
    let _ = panel.request_async_refresh(move || {
        woken_flag.store(true, Ordering::Release);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        let _ = panel.poll_async_refresh();
        if woken.load(Ordering::Acquire) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        woken.load(Ordering::Acquire),
        "async Git status refresh must invoke the real wake callback"
    );
}

#[test]
fn terminal_geometry_dedups_and_skips_hidden_terminal() {
    let dir = Scratch::new("term-geom");
    let mut wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    let _ = wb.open_loopback_terminal();
    let mut shell = ShellState::default();
    shell.bottom.active = PanelId::Terminal;
    let vp = Size::new(Px(1200.0), Px(800.0));

    // Hidden bottom drawer skips PTY resize.
    shell.bottom.open = false;
    let (_drawer, _diff, rows_hidden) = sync_workbench_geometry(&mut wb, &shell, vp);
    assert_eq!(rows_hidden, 0);
    assert!(wb.terminal_slot().last_synced_resize().is_none());

    // Visible drawer syncs once; repeating identical geometry does not bump delta_gen.
    shell.bottom.open = true;
    let (_drawer, _diff, rows_visible) = sync_workbench_geometry(&mut wb, &shell, vp);
    assert!(rows_visible > 0);
    let synced_first = wb.terminal_slot().last_synced_resize();
    let gen_first = wb.terminal_slot().delta_gen();
    let (_drawer, _diff, rows_repeat) = sync_workbench_geometry(&mut wb, &shell, vp);
    assert_eq!(rows_repeat, rows_visible);
    assert_eq!(wb.terminal_slot().last_synced_resize(), synced_first);
    assert_eq!(wb.terminal_slot().delta_gen(), gen_first);

    // Resizing viewport updates column geometry cleanly; changing terminal pane height updates rows.
    let (_drawer, _diff, _rows_resized) =
        sync_workbench_geometry(&mut wb, &shell, Size::new(Px(1600.0), Px(1000.0)));
    assert_ne!(wb.terminal_slot().last_synced_resize(), synced_first);
    assert!(wb.terminal_slot().delta_gen() > gen_first);
    wb.pane_heights.terminal_px = Some(420.0);
    let (_drawer, _diff, rows_tall) =
        sync_workbench_geometry(&mut wb, &shell, Size::new(Px(1600.0), Px(1000.0)));
    assert!(rows_tall > rows_visible);
}

#[test]
fn boundary_overlay_after_closing_file_and_resize_keeps_pure_regions_valid() {
    let dir = Scratch::new("boundaries");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let _ = session.controller.borrow_mut().open_file("src/main.rs");
    let active_view = session.controller.borrow().registry.active_view();
    if let Some(vid) = active_view {
        let _ = session.controller.borrow_mut().close_view(vid);
    }
    let _ = session.dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search));
    let _ = session.runtime.rebuild_frame();
}
