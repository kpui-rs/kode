// @author kongweiguang

//! Regression tests for topbar hairline, panel borders, and neutral active stripe styling.

use super::*;
use kpui::prelude::{HeadlessHost, Size, WindowId};

#[test]
fn frame_renders_flat_one_pixel_dividers_and_active_stripe() {
    let dir = std::env::temp_dir().join(format!("kode-p4-frame-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("fixture build failed: {e}"));
    let colors = crate::workbench_app::theme::DARK;
    let quads = session.runtime.frame_plan().quads();
    let has_topbar_hairline = quads.iter().any(|q| {
        q.bounds[1].abs() <= 1.0
            && q.bounds[2] >= 1200.0
            && (q.bounds[3] - TOP_BAR).abs() <= 1.0
            && q.border_widths_q2[2] >= 4
            && q.border_color == colors.divider.0
    });
    assert!(
        has_topbar_hairline,
        "expected 1px bottom hairline on topbar"
    );
    let has_left_dock_divider = quads.iter().any(|q| {
        (q.bounds[0] - STRIPE_W).abs() <= 1.0
            && q.bounds[2] >= 200.0
            && q.bounds[3] >= 200.0
            && q.border_widths_q2[1] >= 4
            && q.border_color == colors.divider.0
    });
    assert!(
        has_left_dock_divider,
        "expected a 1px right divider on the left dock"
    );
    let has_active_stripe = quads.iter().any(|q| {
        (q.bounds[2] - STRIPE_BTN).abs() <= 1.0
            && (q.bounds[3] - STRIPE_BTN).abs() <= 1.0
            && q.bg_color_a == colors.stripe_active_bg.0
    });
    assert!(
        has_active_stripe,
        "active stripe must use its neutral active surface"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
