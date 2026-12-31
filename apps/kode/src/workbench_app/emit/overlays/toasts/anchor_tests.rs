// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests proving Toast cards stay anchored to the window bottom-right corner
//! independent of open bottom docks, wrap multi-line bodies cleanly, and stay clickable.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::host::{HostCapabilities, RuntimeHost};
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, PointerButton, WindowConfig};
use kpui::prelude::{LocalNodeKey, NodeKey, Point, Px, ScaleFactor, Size, WindowId};

use super::TOAST_ROOT_KEY;
use super::layout::{
    MAX_TOAST_BODY_LINES, TOAST_BOTTOM_INSET_PX, TOAST_CLOSE_PX, TOAST_PAD_X_PX,
    TOAST_RIGHT_INSET_PX, toast_content_width, toast_stack_layout, wrap_toast_body,
};
use crate::fixture::host::HitTestHostExt;
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::chrome::tokens::{STATUS_HEIGHT, STRIPE_W, TOAST_WIDTH_PX};
use crate::workbench_app::font_metrics::text_width_px;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::services::notifications::{NotificationRequest, ToastSeverity};
use crate::workbench_app::shell_state::{PanelId, SettingsState};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct AnchorTestHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: MockPlatformHost,
}

impl RuntimeHost for AnchorTestHost {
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
            frame_presentation: false,
        }
    }
}

impl HitTestHostExt for AnchorTestHost {}

fn new_anchor_session(
    label: &str,
    viewport: Size<Px>,
) -> (PathBuf, MockPlatformHost, WorkbenchSession<AnchorTestHost>) {
    let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("kode-w27-toast-{label}-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let mut platform = MockPlatformHost::new();
    let window_id = platform
        .create_window(WindowConfig::new("w27-toast-anchor", viewport))
        .unwrap_or_else(|e| panic!("create_window failed: {e}"));
    let host = AnchorTestHost {
        window_id,
        viewport,
        platform: platform.clone(),
    };
    let session = create_workbench_runtime_with_settings(
        &crate::workbench_app::WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        window_id,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    (dir, platform, session)
}

fn push_notice(session: &mut WorkbenchSession<AnchorTestHost>) {
    let _ = session.dispatch_message(WorkbenchMsg::SettingsH3(
        SettingsH3Action::SetThemePreset(1).encode(),
    ));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
}

#[test]
fn toast_anchor_is_identical_with_closed_terminal_and_git_log_bottom_docks() {
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let (dir, _platform, mut session) = new_anchor_session("dock-states", viewport);
    push_notice(&mut session);

    // Cycle through closed (0px), Terminal bottom dock, and Git Log bottom dock via real routes.
    let cases = [
        ("closed", None),
        ("terminal", Some(PanelId::Terminal)),
        ("git_log", Some(PanelId::Git)),
        ("problems", Some(PanelId::Problems)),
    ];
    let mut baseline: Option<(f32, f32, f32)> = None;
    for (label, panel) in cases {
        if let Some(id) = panel {
            let _ = session.dispatch_message(WorkbenchMsg::ToggleBottomPanel(id));
        }
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed for {label}: {e}"));
        let ov = session
            .runtime
            .kernel()
            .committed_layout_override(
                session.scopes.overlay,
                LocalNodeKey::semantic(TOAST_ROOT_KEY),
            )
            .unwrap_or_else(|| panic!("missing overlay override for {label}"));
        let snapshot = (ov.offset_x_px(), ov.offset_y_px(), ov.width_px());
        let expected_x = viewport.width.0 - STRIPE_W - 12.0 - TOAST_WIDTH_PX;
        assert!(
            (snapshot.0 - expected_x).abs() < 0.01,
            "case={label}: x={} expected={expected_x}",
            snapshot.0
        );
        assert!(
            (snapshot.2 - TOAST_WIDTH_PX).abs() < 0.01,
            "case={label} width={}",
            snapshot.2
        );
        let state = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state failed: {e}"));
        let expected_open = panel.is_some();
        assert_eq!(
            state.0.shell.bottom.open, expected_open,
            "case={label} bottom dock open state mismatch"
        );
        let (visible, overflow) = state.0.shell.notifications.visible_toasts();
        let computed = toast_stack_layout(
            viewport.width.0,
            viewport.height.0,
            &visible,
            overflow > 0,
        );
        let expected_bottom = viewport.height.0 - STATUS_HEIGHT - 12.0;
        assert!(
            (computed.y + computed.height - expected_bottom).abs() < 0.01,
            "case={label} computed bottom={} expected={expected_bottom}",
            computed.y + computed.height
        );
        assert!(
            (computed.x + computed.width - (viewport.width.0 - STRIPE_W - 12.0)).abs() < 0.01,
            "case={label} computed right={}",
            computed.x + computed.width
        );
        if let Some(prev) = baseline {
            assert!(
                (snapshot.0 - prev.0).abs() < 0.01
                    && (snapshot.1 - prev.1).abs() < 0.01
                    && (snapshot.2 - prev.2).abs() < 0.01,
                "toast anchor drifted for {label}: {snapshot:?} vs {prev:?}"
            );
        } else {
            baseline = Some(snapshot);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn toast_close_button_remains_clickable_over_open_terminal_dock() {
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let (dir, platform, mut session) = new_anchor_session("click-over-terminal", viewport);
    let _ = session.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal));
    push_notice(&mut session);
    let layout = {
        let state = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state failed: {e}"));
        assert!(state.0.shell.bottom.open, "expected Terminal dock open");
        let (visible, overflow) = state.0.shell.notifications.visible_toasts();
        toast_stack_layout(viewport.width.0, viewport.height.0, &visible, overflow > 0)
    };
    let close_x = layout.x + layout.width - TOAST_PAD_X_PX / 2.0 - TOAST_CLOSE_PX / 2.0;
    let close_y = layout.y + 10.0 + TOAST_CLOSE_PX / 2.0;
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    for pressed in [true, false] {
        platform.push_event(PlatformEvent::PointerButton {
            window,
            button: PointerButton::Primary,
            pressed,
            position: Point::new(Px(close_x), Px(close_y)),
        });
    }
    platform.push_event(PlatformEvent::WindowDestroyed { window });
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|e| panic!("run failed: {e}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state failed: {e}"));
    assert!(
        state.0.shell.notifications.visible_toasts().0.is_empty(),
        "clicking toast close button over an open Terminal dock must dismiss the card"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wrap_toast_body_preserves_words_and_caps_lines_with_ellipsis() {
    let width = toast_content_width(TOAST_WIDTH_PX);
    let font_px = crate::workbench_app::chrome::tokens::font_scale().base().0;
    let summary = "Replaced 1 file / 2 matches (reloaded 0, conflicts 0, skipped 0, failed 0)";
    let lines = wrap_toast_body(summary, width, font_px, MAX_TOAST_BODY_LINES);
    assert!(
        lines.len() >= 2 && lines.len() <= MAX_TOAST_BODY_LINES,
        "expected 2..=3 wrapped lines, got {lines:?}"
    );
    assert_eq!(lines.join(" "), summary, "summary must not truncate prematurely");
    for line in &lines {
        assert!(text_width_px(line, font_px) <= width + 0.01, "line overflow: {line:?}");
    }

    let huge = "diagnostic ".repeat(40);
    let capped = wrap_toast_body(&huge, width, font_px, MAX_TOAST_BODY_LINES);
    assert_eq!(capped.len(), MAX_TOAST_BODY_LINES);
    assert!(
        capped[MAX_TOAST_BODY_LINES - 1].ends_with('…'),
        "final overflow line must end with ellipsis: {capped:?}"
    );
}

#[test]
fn wrapped_multi_line_toast_stays_above_statusbar_and_left_of_right_rail() {
    let mut store = crate::workbench_app::services::notifications::NotificationStore::new();
    let _ = store.push(
        NotificationRequest {
            progress_key: None,
            severity: ToastSeverity::Success,
            title: "Replace Complete".to_owned(),
            body: "Replaced 1 file / 2 matches (reloaded 0, conflicts 0, skipped 0, failed 0)"
                .to_owned(),
            progress: None,
            actions: Vec::new(),
            source: "Search",
        },
        100,
    );
    let (visible, overflow) = store.visible_toasts();
    let layout = toast_stack_layout(1280.0, 820.0, &visible, overflow > 0);
    assert!(
        (layout.y + layout.height - (820.0 - TOAST_BOTTOM_INSET_PX)).abs() < 0.01,
        "layout={layout:?}"
    );
    assert!(
        (layout.x + layout.width - (1280.0 - TOAST_RIGHT_INSET_PX)).abs() < 0.01,
        "layout={layout:?}"
    );
}

#[test]
fn toast_emits_strictly_before_statusbar_eol_picker_and_interactive_overlays() {
    use crate::workbench_app::emit::statusbar::pickers::StatusbarPickerKind;
    use crate::workbench_app::shell_state::PopupKind;

    let viewport = Size::new(Px(1280.0), Px(820.0));
    let (dir, _platform, mut session) = new_anchor_session("zorder-eol-picker", viewport);
    push_notice(&mut session);

    let assert_toast_behind = |session: &mut WorkbenchSession<AnchorTestHost>, target: NodeKey, label: &str| {
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed for {label}: {e}"));
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or(&[]);
        let toast_idx = slots
            .iter()
            .position(|slot| slot.key == TOAST_ROOT_KEY)
            .unwrap_or_else(|| panic!("missing toast slot for {label}"));
        let target_idx = slots
            .iter()
            .position(|slot| slot.key == target)
            .unwrap_or_else(|| panic!("missing {label} slot"));
        assert!(
            toast_idx < target_idx,
            "passive toast ({toast_idx}) must emit strictly BEFORE {label} ({target_idx}) so {label} paints on top"
        );
    };

    // 1. Statusbar EOL picker paints strictly on top of an active Toast.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(
        crate::workbench_app::emit::statusbar::actions::StatusbarMsg::TogglePicker(
            StatusbarPickerKind::Eol,
        ),
    ));
    let picker_key = NodeKey::from_str("kode/statusbar/picker");
    assert_toast_behind(
        &mut session,
        NodeKey::from_str("kode/statusbar/picker/scrim"),
        "statusbar EOL picker scrim",
    );
    assert_toast_behind(
        &mut session,
        picker_key,
        "statusbar EOL picker card",
    );
    // Prove scene FramePlan quad paint order puts Toast strictly before the EOL picker card.
    {
        let toast_ov = session
            .runtime
            .kernel()
            .committed_layout_override(
                session.scopes.overlay,
                LocalNodeKey::semantic(TOAST_ROOT_KEY),
            )
            .unwrap_or_else(|| panic!("missing toast layout override"));
        let picker_ov = session
            .runtime
            .kernel()
            .committed_layout_override(
                session.scopes.overlay,
                LocalNodeKey::semantic(picker_key),
            )
            .unwrap_or_else(|| panic!("missing picker layout override"));
        let (tx, ty, tw) = (
            toast_ov.offset_x_px(),
            toast_ov.offset_y_px(),
            toast_ov.width_px(),
        );
        let (px, py, pw) = (
            picker_ov.offset_x_px(),
            picker_ov.offset_y_px(),
            picker_ov.width_px(),
        );
        let plan = session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("eol picker frame plan: {e}"));
        let find_quad = |ox: f32, oy: f32, ow: f32| {
            plan.quads().iter().position(|q| {
                (q.bounds[0] - ox).abs() < 2.0
                    && (q.bounds[1] - oy).abs() < 2.0
                    && (q.bounds[2] - ow).abs() < 2.0
            })
        };
        let toast_quad_idx =
            find_quad(tx, ty, tw).unwrap_or_else(|| panic!("missing toast quad in FramePlan"));
        let picker_quad_idx = find_quad(px, py, pw)
            .unwrap_or_else(|| panic!("missing statusbar EOL picker quad in FramePlan"));
        assert!(
            toast_quad_idx < picker_quad_idx,
            "toast quad ({toast_quad_idx}) must precede EOL picker quad ({picker_quad_idx}) in FramePlan paint order"
        );
    }

    // 2. Branch popup paints strictly on top of an active Toast.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(
        crate::workbench_app::emit::statusbar::actions::StatusbarMsg::ClosePicker,
    ));
    let _ = session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch));
    assert_toast_behind(
        &mut session,
        NodeKey::from_str("kode/popup/scrim"),
        "branch popup scrim",
    );

    // 3. Blame popover paints strictly on top of an active Toast.
    let _ = session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        st.0.shell.w6.git_gutter_sync.set_blame_popover(Some(
            crate::workbench_app::emit::overlays::blame_popover::BlamePopoverState {
                line_number: 1,
                anchor_rect: kpui::prelude::Rect::from_xywh(60.0, 120.0, 176.0, 22.0),
                repo_root: None,
                repo_rel_path: "main.rs".to_owned(),
                display_path: "main.rs".to_owned(),
                info: kode_git::BlameLineInfo::uncommitted(),
            },
        ));
    }
    assert_toast_behind(
        &mut session,
        crate::workbench_app::emit::overlays::blame_popover::BLAME_POPOVER_CARD_KEY,
        "blame popover card",
    );

    // Verify scene FramePlan contains committed overlay quads in paint order.
    let plan = session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("frame plan: {e}"));
    assert!(
        !plan.quads().is_empty(),
        "expected non-empty scene quads for toast + blame popover frame"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
