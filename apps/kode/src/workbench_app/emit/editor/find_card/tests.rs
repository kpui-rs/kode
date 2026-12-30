// @author kongweiguang
#![deny(unsafe_code)]

//! Geometry, right-edge clearance, multiline height cap, and counter tests for `find_card`.

use kode_editor::find::{FindStatus, MatchSpan};

use super::{
    FIND_CARD_DEFAULT_W, FIND_CARD_EXPANDED_H, FIND_CARD_MIN_W, FIND_CARD_RIGHT_CLEARANCE_PX,
    FIND_CARD_SINGLE_H, FIND_CARD_TOP_PX, FIND_INPUT_MAX_H, FindCardGeometry, FindCardState,
};

#[test]
fn geometry_clears_scrollbar_by_20px_at_1280x820_and_narrows_at_500x400() {
    let wide = FindCardGeometry::compute(1280.0, false, 1, 1);
    assert_eq!(wide.width, FIND_CARD_DEFAULT_W);
    assert_eq!(wide.height, FIND_CARD_SINGLE_H);
    assert_eq!(wide.y, FIND_CARD_TOP_PX);
    assert_eq!(wide.right_clearance, 20.0);
    assert!(((1280.0 - (wide.x + wide.width)) - FIND_CARD_RIGHT_CLEARANCE_PX).abs() < 1e-4);

    let narrow = FindCardGeometry::compute(500.0, true, 1, 1);
    assert_eq!(narrow.width, 500.0 - 28.0);
    assert_eq!(narrow.height, FIND_CARD_EXPANDED_H);
    assert!(((500.0 - (narrow.x + narrow.width)) - 20.0).abs() < 1e-4);

    let tiny = FindCardGeometry::compute(200.0, false, 1, 1);
    assert_eq!(tiny.width, FIND_CARD_MIN_W);

    let multi = FindCardGeometry::compute(1280.0, true, 12, 10);
    assert_eq!(multi.query_input_h, FIND_INPUT_MAX_H);
    assert_eq!(multi.replace_input_h, FIND_INPUT_MAX_H);
}

#[test]
fn card_state_uses_real_multiline_inputs_and_tnum_counters() {
    let mut state = FindCardState::new();
    assert_eq!(state.query_input.min_height_px(), 24.0);
    assert_eq!(state.replace_input.min_height_px(), 24.0);

    state.find.begin_generation(1);
    assert_eq!(state.find.status, FindStatus::Scanning);
    assert_eq!(state.find.counter_label(), "0 / 0+");

    state.find.set_matches(vec![MatchSpan::new(0, 3), MatchSpan::new(10, 13)], 2);
    assert_eq!(state.find.counter_label(), "1 / 2");

    state.find.regex_error = Some("unclosed group".to_string());
    assert_eq!(state.find.counter_label(), "0 / 0");

    state.find.card_overlaps_active_match = true;
    assert!((state.opacity() - 0.35).abs() < 1e-4);
}

#[derive(Debug)]
struct ReplaceBarTestHost {
    window_id: kpui::prelude::WindowId,
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
    platform: kpui::platform::MockPlatformHost,
}

impl kpui::host::RuntimeHost for ReplaceBarTestHost {
    fn window_id(&self) -> Option<kpui::prelude::WindowId> {
        Some(self.window_id)
    }
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn kpui::platform::PlatformHost> {
        Some(&mut self.platform)
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for ReplaceBarTestHost {}

fn find_docked_bar_and_row1(
    plan: &kpui::prelude::FramePlan,
    expected_h: (f32, f32),
) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let editor_rect = plan
        .quads()
        .iter()
        .find(|q| q.bounds[2] >= 700.0 && q.bounds[2] <= 1150.0 && q.bounds[3] >= 500.0)
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("expected editor card quad at 1280x820"));
    let bar_rect = plan
        .quads()
        .iter()
        .find(|q| {
            (q.bounds[2] - editor_rect[2]).abs() <= 1.0
                && q.bounds[3] >= expected_h.0
                && q.bounds[3] <= expected_h.1
                && (q.bounds[0] - editor_rect[0]).abs() <= 1.0
                && (q.bounds[1] - (editor_rect[1] + 36.0)).abs() <= 1.5
        })
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("expected docked bar quad in {editor_rect:?}"));
    let row1 = plan
        .quads()
        .iter()
        .find(|q| {
            q.bounds[0] >= editor_rect[0] - 1.0
                && q.bounds[0] <= editor_rect[0] + 1.0
                && q.bounds[2] >= editor_rect[2] - 20.0
                && (q.bounds[3] - 22.0).abs() <= 2.0
        })
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("expected active line 1 row quad below {bar_rect:?}"));
    (editor_rect, bar_rect, row1)
}

#[test]
fn w28_docked_replace_bar_is_62px_full_width_and_pushes_code_down() {
    use crate::workbench_app::messages::WorkbenchMsg;
    use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
    use kpui::prelude::{Px, Size};
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w28-rep-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    std::fs::write(dir.join("main.rs"), "fn alpha() {}\nfn beta() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));

    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("replace-bar-test", viewport))
        .unwrap_or_else(|e| panic!("window failed: {e}"));
    let host = ReplaceBarTestHost { window_id: window, viewport, platform: platform.clone() };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("main.rs");
    session.dispatch_message(WorkbenchMsg::OpenFile(id)).unwrap_or_else(|e| panic!("{e}"));
    platform.push_event(PlatformEvent::KeyInput { window, virtual_key: 0x52, pressed: true, modifiers: 2 });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("{e}"));

    let (_editor_rect, replace_rect, replace_row1) =
        find_docked_bar_and_row1(session.runtime.frame_plan(), (61.0, 64.0));
    assert!(
        replace_row1[1] >= replace_rect[1] + replace_rect[3] - 0.5,
        "line 1 row {replace_row1:?} overlapped docked Replace bar {replace_rect:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
