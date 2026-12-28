// @author kongweiguang
#![deny(unsafe_code)]

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::SearchPanelState;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

#[test]
fn poll_async_services_requests_redraw_on_zero_hit_search_completion() {
    let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("kode-zero-hit-search-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));

    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    // Drain initial startup Explorer work so only our search completion triggers redraw.
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let mut controller = session.controller.borrow_mut();
        if !controller.poll_async_services() && !controller.has_pending_async_work() {
            break;
        }
        std::thread::yield_now();
    }

    session
        .controller
        .borrow_mut()
        .search("zzzz-definitely-zero-hits-pattern")
        .unwrap_or_else(|e| panic!("search start failed: {e}"));

    let search_deadline = Instant::now() + Duration::from_secs(2);
    let mut requested_redraw = false;
    while Instant::now() < search_deadline {
        let mut controller = session.controller.borrow_mut();
        if controller.poll_async_services() {
            requested_redraw = true;
        }
        if controller.search_state() == SearchPanelState::Complete {
            break;
        }
        std::thread::yield_now();
    }
    assert_eq!(
        session.controller.borrow().search_state(),
        SearchPanelState::Complete
    );
    assert!(
        requested_redraw,
        "zero-hit search completion must trigger poll_async_services() -> true"
    );
    assert!(!session.controller.borrow_mut().poll_async_services());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_repo_instance_and_shared_console() {
    let dir = std::env::temp_dir().join(format!("kode-wpe1-single-repo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let init = std::process::Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["init", "-b", "main"])
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(init.status.success());

    let mut wb = super::KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let panel_svc = wb
        .git
        .service()
        .cloned()
        .unwrap_or_else(|| panic!("missing panel svc"));
    let log_svc = wb
        .git_log
        .service()
        .cloned()
        .unwrap_or_else(|| panic!("missing log svc"));
    assert!(std::sync::Arc::ptr_eq(&panel_svc, &log_svc));
    assert_eq!(panel_svc.repo_id(), kode_git::RepoId::new(1));

    // Both GitPanel (status) and GitLogController (log refresh) write into the single 2,000-entry ring buffer.
    let snap = panel_svc.console_snapshot();
    assert_eq!(wb.git_log.console_count(), snap.len());
    assert!(snap.len() >= 2);
    assert!(
        snap.entries()
            .iter()
            .any(|e| e.command_label.contains("porcelain=v2 -z -b"))
    );
    let initial_console = wb.git_log.console_count();

    // Single refresh_git_state pass records exactly 1 status subprocess (no double/branch spawn).
    wb.refresh_git_state();
    assert_eq!(wb.git_log.console_count(), initial_console + 1);

    // Disabling git_auto_refresh genuinely gates the watcher coalescer.
    wb.set_git_auto_refresh(false);
    assert!(!panel_svc.is_auto_refresh_enabled());
    wb.set_git_auto_refresh(true);
    assert!(panel_svc.is_auto_refresh_enabled());

    let _ = fs::remove_dir_all(&dir);
}
