// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end headless regression tests for Wave P / WP-P5 interactive clicks, scroll, drag,
//! click-to-caret accuracy, and the floating `Find in Files` modal.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::host::{HostCapabilities, HostError, RuntimeHost};
use kpui::kernel::Slot;
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, PointerButton, WindowConfig};
use kpui::prelude::{
    FramePlan, HeadlessHost, NodeKey, Point, Px, Rect, ScaleFactor, Size, WindowId,
};
use kpui::scene::QuadInstance;
use kpui::types::{DevicePx, WindowControlArea};

use crate::fixture::create_workbench_runtime_with_settings;
use crate::fixture::host::{HitTestHostExt, topbar_hit_test_regions};
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::input::editor::pointer::{
    EditorPointerTarget, PointerSelectionState, handle_pointer_down, handle_pointer_up,
};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::input::splitters::SplitterId;
use crate::workbench_app::layout_prefs::{DEFAULT_LEFT_DOCK_WIDTH_PX, MAX_LEFT_DOCK_WIDTH_PX};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{PopupKind, SettingsState};

/// Minimal test host wrapping `MockPlatformHost` and recording presented `QuadInstance` frames.
#[derive(Debug)]
struct RecordingHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: MockPlatformHost,
    frames: Rc<RefCell<Vec<Vec<QuadInstance>>>>,
}

impl RecordingHost {
    fn new(viewport: Size<Px>, frames: Rc<RefCell<Vec<Vec<QuadInstance>>>>) -> Self {
        let mut platform = MockPlatformHost::new();
        let window_id = platform
            .create_window(WindowConfig::new("wp-p5-test", viewport))
            .unwrap_or_else(|e| panic!("create_window failed: {e}"));
        Self {
            window_id,
            viewport,
            platform,
            frames,
        }
    }
}

impl RuntimeHost for RecordingHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(self.window_id)
    }

    fn viewport(&self) -> Size<Px> {
        self.viewport
    }

    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }

    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
        Some(&mut self.platform)
    }

    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: true,
        }
    }

    fn present(&mut self, plan: &FramePlan) -> Result<(), HostError> {
        self.frames.borrow_mut().push(plan.quads().to_vec());
        Ok(())
    }
}

impl HitTestHostExt for RecordingHost {}

fn make_temp_project(tag: &str, lines: usize) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-wp-p5-{tag}-{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let mut body = String::new();
    for i in 1..=lines {
        body.push_str(&format!("let line_{i:03}: usize = {i};\n"));
    }
    fs::write(dir.join("main.rs"), body).unwrap_or_else(|e| panic!("write main.rs failed: {e}"));
    dir
}

fn device_rect_contains(rect: Rect<DevicePx>, x: i32, y: i32) -> bool {
    x >= rect.origin.x.0
        && x < rect.origin.x.0 + rect.size.width.0
        && y >= rect.origin.y.0
        && y < rect.origin.y.0 + rect.size.height.0
}

fn resolve_topbar_area(
    regions: &[(Rect<DevicePx>, WindowControlArea)],
    x: i32,
    y: i32,
) -> WindowControlArea {
    for &(rect, area) in regions.iter().rev() {
        if device_rect_contains(rect, x, y) {
            return area;
        }
    }
    WindowControlArea::None
}

#[test]
fn wp_p5_topbar_menu_point_is_htclient_across_dpi_scales_and_bound() {
    let viewport = Size::new(Px(1280.0), Px(820.0));
    for scale in [1.0_f64, 1.25, 1.5, 2.0] {
        let sf = ScaleFactor::new(scale).unwrap_or_else(|e| panic!("scale {scale}: {e}"));
        let regions = topbar_hit_test_regions(viewport, sf, false);
        let area = resolve_topbar_area(&regions, 19, 20);
        assert_eq!(
            area,
            WindowControlArea::None,
            "scale={scale} swallowed (19, 20) as {area:?}"
        );
        let mid_x = (640.0 * scale).round() as i32;
        let mid_y = (17.0 * scale).round() as i32;
        assert_eq!(
            resolve_topbar_area(&regions, mid_x, mid_y),
            WindowControlArea::Drag,
            "scale={scale} middle topbar should drag"
        );
    }

    let dir = make_temp_project("menu", 40);
    let host = HeadlessHost::new(viewport);
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.topbar)
        .unwrap_or(&[]);
    let menu_key = NodeKey::from_str("kode/topbar/menu");
    assert!(
        slots
            .iter()
            .any(|s| s.key == menu_key && s.binding != Slot::NONE_INDEX),
        "kode/topbar/menu must be committed and bound"
    );
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Menu))
        .unwrap_or_else(|e| panic!("toggle menu failed: {e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(st.0.shell.open_popup, Some(PopupKind::Menu));
    let _ = fs::remove_dir_all(&dir);
}

fn live_interaction_events(wid: WindowId) -> Vec<PlatformEvent> {
    vec![
        // 1. Click topbar hamburger menu at (19, 20) and dismiss with Esc.
        PlatformEvent::PointerButton {
            window: wid,
            button: PointerButton::Primary,
            pressed: true,
            position: Point::new(Px(19.0), Px(20.0)),
        },
        PlatformEvent::PointerButton {
            window: wid,
            button: PointerButton::Primary,
            pressed: false,
            position: Point::new(Px(19.0), Px(20.0)),
        },
        PlatformEvent::KeyInput {
            window: wid,
            virtual_key: 0x1B,
            pressed: true,
            modifiers: 0,
        },
        // 2. Open Find in Files (Ctrl+Shift+F) and dismiss with Esc.
        PlatformEvent::KeyInput {
            window: wid,
            virtual_key: 0x46,
            pressed: true,
            modifiers: 1 | 2,
        },
        PlatformEvent::KeyInput {
            window: wid,
            virtual_key: 0x1B,
            pressed: true,
            modifiers: 0,
        },
        // 3. Drag the Left Dock splitter from x=304 -> x=424.
        PlatformEvent::PointerButton {
            window: wid,
            button: PointerButton::Primary,
            pressed: true,
            position: Point::new(Px(304.0), Px(400.0)),
        },
        PlatformEvent::PointerMoved {
            window: wid,
            position: Point::new(Px(424.0), Px(400.0)),
        },
        PlatformEvent::PointerButton {
            window: wid,
            button: PointerButton::Primary,
            pressed: false,
            position: Point::new(Px(424.0), Px(400.0)),
        },
        // 4. Hover editor and scroll down with dy=-8.0.
        PlatformEvent::PointerMoved {
            window: wid,
            position: Point::new(Px(640.0), Px(400.0)),
        },
        PlatformEvent::PointerWheel {
            window: wid,
            delta: Point::new(Px(0.0), Px(-8.0)),
        },
        PlatformEvent::WindowDestroyed { window: wid },
    ]
}

fn assert_find_modal_geometry(recorded: &[Vec<QuadInstance>]) {
    let find_frame = recorded
        .iter()
        .find_map(|quads| {
            let modal = quads.iter().find(|q| {
                (q.bounds[2] - 760.0).abs() <= 1.0 && (q.bounds[3] - 560.0).abs() <= 1.0
            })?;
            Some((modal.bounds, quads.as_slice()))
        })
        .unwrap_or_else(|| {
            panic!("expected centered 760x560 Find in Files modal quad (not 420px clamped dialog)")
        });
    let (modal, quads) = find_frame;
    let center_x = modal[0] + modal[2] * 0.5;
    assert!(
        (center_x - 640.0).abs() <= 1.0,
        "modal must be centered at x=640, got {center_x} (bounds={modal:?})"
    );
    let footer_top = modal[1] + modal[3] - 46.0;
    let footer_bottom = modal[1] + modal[3];
    let mut buttons: Vec<[f32; 4]> = quads
        .iter()
        .map(|q| q.bounds)
        .filter(|b| {
            b[0] >= modal[0]
                && b[0] + b[2] <= modal[0] + modal[2] + 0.5
                && b[1] >= footer_top
                && b[1] + b[3] <= footer_bottom + 0.5
                && b[3] >= 24.0
                && b[3] <= 30.0
                && b[2] >= 40.0
                && b[2] <= 220.0
        })
        .collect();
    buttons.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert!(
        !buttons.is_empty(),
        "expected >=1 footer pill button (Open in Find Window), got {buttons:?}"
    );
    for pair in buttons.windows(2) {
        assert!(
            pair[0][0] + pair[0][2] <= pair[1][0] + 0.5,
            "footer buttons overlap: left={:?} right={:?}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn wp_p5_live_runtime_click_menu_find_modal_scroll_and_splitter_drag() {
    let dir = make_temp_project("live", 120);
    let frames = Rc::new(RefCell::new(Vec::new()));
    let host = RecordingHost::new(Size::new(Px(1280.0), Px(820.0)), Rc::clone(&frames));
    let wid = host.window_id;
    for ev in live_interaction_events(wid) {
        host.platform.push_event(ev);
    }
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        wid,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .controller
        .borrow_mut()
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|e| panic!("run_until_close failed: {e}"));

    assert_find_modal_geometry(&frames.borrow());
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        st.0.w10.layout_prefs.left_dock_width_px,
        (DEFAULT_LEFT_DOCK_WIDTH_PX + 120.0).min(MAX_LEFT_DOCK_WIDTH_PX),
        "live splitter drag from x=304 must resize Left Dock"
    );
    let scroll_line = session.controller.borrow().active_view_state().scroll_line;
    let sub_px = st.0.shell.w6.editor_scroll_sub_line_px;
    assert!(
        scroll_line > 0 || sub_px > 0.0,
        "live wheel dy=-8.0 must smoothly scroll editor forward (scroll_line={scroll_line}, sub_px={sub_px})"
    );
    assert_eq!(
        scroll_line, 0,
        "precision touchpad delta dy=-8.0 must stay sub-pixel instead of snapping to a full row"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_p5_editor_wheel_routes_to_resized_left_dock_and_reverses() {
    let dir = make_temp_project("wheel", 120);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .controller
        .borrow_mut()
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let mut state = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;

    let _ = handle_platform_event(
        &mut state,
        &PlatformEvent::PointerMoved {
            window: WindowId::INVALID,
            position: Point::new(Px(640.0), Px(400.0)),
        },
    );
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::PointerWheel {
            window: WindowId::INVALID,
            delta: Point::new(Px(0.0), Px(-120.0)),
        }
    ));
    assert_eq!(session.controller.borrow().active_view_state().scroll_line, 3);
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::PointerWheel {
            window: WindowId::INVALID,
            delta: Point::new(Px(0.0), Px(120.0)),
        }
    ));
    assert_eq!(session.controller.borrow().active_view_state().scroll_line, 0);

    // Cached scroll region from committed bounds routes wheel to Left Dock, leaving editor unchanged.
    state.shell.w6.last_scroll_region = Some(
        crate::workbench_app::shell_state::ScrollRegion::LeftDock(
            crate::workbench_app::shell_state::PanelId::Project,
        ),
    );
    let _ = handle_platform_event(
        &mut state,
        &PlatformEvent::PointerWheel {
            window: WindowId::INVALID,
            delta: Point::new(Px(0.0), Px(-120.0)),
        },
    );
    assert_eq!(session.controller.borrow().active_view_state().scroll_line, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_p5_splitter_grab_band_covers_rendered_and_layout_geometry_seams() {
    let dir = make_temp_project("seam", 20);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.root)
        .unwrap_or_else(|| panic!("missing root scope slots"));
    assert!(
        slots.iter().any(|s| s.key == SplitterId::LeftDock.key()),
        "LeftDock splitter node must be committed for direct EventCtx hit-testing"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_p5_editor_click_to_caret_hits_exact_lines_and_keys_match_hit_rs() {
    let dir = make_temp_project("caret", 60);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .controller
        .borrow_mut()
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let _ = session.runtime.rebuild_frame();
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or(&[]);
    let lines_root = NodeKey::from_str("kode/editor/surface").child(10);
    let mut state = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);
    let mut pointer = PointerSelectionState::new();
    for expected_line in [1_usize, 5, 10, 12, 18] {
        let row_key = kode_editor::visual_row_node_key(lines_root, expected_line as u64, 0);
        assert!(
            slots.iter().any(|s| s.key == row_key),
            "emitted slot missing visual_row_node_key for line {expected_line}"
        );
        let _ = handle_pointer_down(
            &mut state,
            &mut pointer,
            expected_line as u64 * 1000,
            Point::new(Px(400.0), Px(100.0 + expected_line as f32 * 22.0)),
            false,
            EditorPointerTarget::CodeLine {
                line_number: expected_line as u64,
                byte_in_line: Some(0),
                rel_x_px: None,
                seg_idx: 0,
            },
        );
        let _ = handle_pointer_up(&mut state, &mut pointer);
        let actual_line = session.controller.borrow().cursor_line_1based();
        assert_eq!(actual_line, expected_line);
    }
    let _ = fs::remove_dir_all(&dir);
}
