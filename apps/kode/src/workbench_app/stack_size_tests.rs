// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests guarding stack frame budgets and deterministic worker teardown.

use std::mem::size_of;

use kpui::prelude::{HeadlessHost, WindowConfig, WindowId};

use super::WorkbenchApp;
use super::chrome::{ChromeStyles, ThemeStyleSets};
use super::controller::KodeWorkbench;
use super::emit::RenderContext;
use super::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use super::model::{
    BottomPanelView, EditorAreaView, LeftPanelView, OverlayView, RightPanelView, StatusView,
    TopbarView, WorkbenchView,
};
use super::shell_state::ShellState;

/// Keeps hot value types small so Debug builds stay well below Windows' 1 MiB main-thread stack.
#[test]
fn hot_workbench_type_sizes_stay_within_stack_budget() {
    assert!(size_of::<WorkbenchMsg>() <= 64);
    assert!(size_of::<ThemeStyleSets>() <= 64);
    assert!(size_of::<RenderContext<'_>>() <= 512);
    assert!(size_of::<ChromeStyles>() <= 3 * 1024);
    assert!(size_of::<WorkbenchRoutes>() <= 2 * 1024);
    assert!(size_of::<WorkbenchApp>() <= 2 * 1024);
    assert!(size_of::<EditorAreaView>() <= 2 * 1024);
    assert!(size_of::<LeftPanelView>() <= 1024);
    assert!(size_of::<RightPanelView>() <= 1024);
    assert!(size_of::<BottomPanelView>() <= 1024);
    assert!(size_of::<TopbarView>() <= 256);
    assert!(size_of::<StatusView>() <= 1024);
    assert!(size_of::<OverlayView>() <= 1024);
    assert!(size_of::<WorkbenchView>() <= 6 * 1024);
    assert!(size_of::<ShellState>() <= 8 * 1024);
    assert!(size_of::<WorkbenchState>() <= 12 * 1024);
    assert!(size_of::<KodeWorkbench>() <= 16 * 1024);
    assert!(
        size_of::<
            kpui::prelude::AppRuntime<
                WorkbenchApp,
                crate::fixture::host::WorkbenchHost<HeadlessHost>,
            >,
        >() <= 16 * 1024
    );
    assert!(size_of::<crate::fixture::WorkbenchSession<HeadlessHost>>() <= 16 * 1024);
}

/// Verifies `fixture_smoke_summary` and `shutdown_for_exit` run repeatedly on a 1 MiB stack.
#[test]
fn fixture_smoke_and_shutdown_succeed_on_default_1mib_stack() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR").to_owned();
    let join = std::thread::Builder::new()
        .name("kode-1mib-stack-smoke".to_owned())
        .stack_size(1024 * 1024)
        .spawn(move || {
            let settings = kode_core::WorkbenchSettings::new();
            let descriptor = WindowConfig::new(
                crate::fixture::WINDOW_TITLE,
                crate::fixture::DEFAULT_VIEWPORT,
            );
            for _ in 0..3 {
                let summary =
                    crate::fixture::fixture_smoke_summary(&settings, &descriptor, &manifest_dir)
                        .unwrap_or_else(|err| panic!("fixture smoke failed: {err}"));
                assert!(summary.contains("\"zero_panic\":true"));
            }
            let mut wb = KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
                .unwrap_or_else(|err| panic!("workbench init failed: {err}"));
            wb.shutdown_for_exit();
            wb.shutdown_for_exit();
        })
        .unwrap_or_else(|err| panic!("stack test thread spawn failed: {err}"));
    join.join()
        .unwrap_or_else(|_| panic!("1 MiB stack smoke thread panicked or overflowed"));
    assert_eq!(WindowId::INVALID, WindowId::INVALID);
}
