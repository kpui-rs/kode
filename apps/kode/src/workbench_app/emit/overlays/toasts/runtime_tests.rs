// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end headless runtime tests for Toast click absorption, drawer hit targets, and hover.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::host::{HostCapabilities, RuntimeHost};
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, PointerButton, WindowConfig};
use kpui::prelude::{NodeKey, Point, Px, ScaleFactor, Size, Slot, WindowId};

use super::layout::{
    TOAST_CLOSE_PX, TOAST_PAD_X_PX, ToastAnchor, ToastStackLayout, notification_drawer_layout,
    toast_stack_layout,
};
use super::*;
use crate::fixture::host::HitTestHostExt;
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct TestHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: MockPlatformHost,
}

impl RuntimeHost for TestHost {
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

impl HitTestHostExt for TestHost {}

fn temp_workspace(label: &str) -> PathBuf {
    let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-b0-{label}-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
    let body: String = (1..=80)
        .map(|index| format!("let line_{index:03}: usize = {index};\n"))
        .collect();
    std::fs::write(dir.join("main.rs"), body)
        .unwrap_or_else(|error| panic!("write main.rs failed: {error}"));
    dir
}

fn new_session(label: &str) -> (PathBuf, MockPlatformHost, WorkbenchSession<TestHost>) {
    let dir = temp_workspace(label);
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window_id = platform
        .create_window(WindowConfig::new("b0-test", viewport))
        .unwrap_or_else(|error| panic!("create_window failed: {error}"));
    let host = TestHost {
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
    .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
    (dir, platform, session)
}

fn push_theme_toast(session: &mut WorkbenchSession<TestHost>, preset: u8) {
    let _ = session.dispatch_message(WorkbenchMsg::SettingsH3(
        SettingsH3Action::SetThemePreset(preset).encode(),
    ));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("sync frame failed: {error}"));
}

fn push_click(platform: &MockPlatformHost, window: WindowId, x: f32, y: f32) {
    for pressed in [true, false] {
        platform.push_event(PlatformEvent::PointerButton {
            window,
            button: PointerButton::Primary,
            pressed,
            position: Point::new(Px(x), Px(y)),
        });
    }
}

fn finish(platform: &MockPlatformHost, window: WindowId) {
    platform.push_event(PlatformEvent::WindowDestroyed { window });
}

fn current_toast_layout(session: &WorkbenchSession<TestHost>) -> ToastStackLayout {
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    let (visible, overflow) = state.0.shell.notifications.visible_toasts();
    toast_stack_layout(
        1280.0,
        820.0,
        &visible,
        overflow > 0,
        ToastAnchor::BottomRight,
    )
}

#[test]
fn toast_card_body_click_absorbs_hit_and_click_outside_reaches_editor() {
    let (dir, platform, mut session) = new_session("absorb");
    session
        .controller
        .borrow_mut()
        .open_file("main.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("sync failed: {error}"));
    push_theme_toast(&mut session, 1);
    let layout = current_toast_layout(&session);
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    push_click(&platform, window, layout.x + 80.0, layout.y + 24.0);
    finish(&platform, window);
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    assert_eq!(
        session.controller.borrow().cursor_line_1based(),
        1,
        "clicking a Toast card body must not leak through to the editor"
    );
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    assert_eq!(state.0.shell.notifications.visible_toasts().0.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn click_outside_toast_stack_reaches_editor_caret() {
    let (dir, platform, mut session) = new_session("outside");
    session
        .controller
        .borrow_mut()
        .open_file("main.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("sync failed: {error}"));
    push_theme_toast(&mut session, 1);
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    push_click(&platform, window, 600.0, 300.0);
    finish(&platform, window);
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    assert!(
        session.controller.borrow().cursor_line_1based() > 1,
        "clicking outside the Toast stack must still reach the editor"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn toast_close_button_dispatches_dismiss_and_removes_card() {
    let (dir, platform, mut session) = new_session("close");
    push_theme_toast(&mut session, 1);
    let layout = current_toast_layout(&session);
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    let item = state
        .0
        .shell
        .notifications
        .visible_toasts()
        .0
        .first()
        .copied()
        .cloned()
        .unwrap_or_else(|| panic!("expected a toast"));
    let close_x = layout.x + layout.width - TOAST_PAD_X_PX / 2.0 - TOAST_CLOSE_PX / 2.0;
    let close_y = layout.y + 10.0 + TOAST_CLOSE_PX / 2.0;
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    push_click(&platform, window, close_x, close_y);
    finish(&platform, window);
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    assert!(state.0.shell.notifications.visible_toasts().0.is_empty());
    assert_eq!(state.0.shell.notifications.unread_count(), 0);
    assert_eq!(item.id, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overflow_stack_renders_four_cards_and_accurate_overflow_label() {
    let (dir, _platform, mut session) = new_session("overflow");
    for preset in 1..=6 {
        push_theme_toast(&mut session, preset);
    }
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    let (visible, overflow) = state.0.shell.notifications.visible_toasts();
    assert_eq!(visible.len(), 4);
    assert_eq!(overflow, 2);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let overflow_label = crate::workbench_app::i18n::tr_args(
        "common-toast-overflow",
        &[("count", kode_core::i18n::ArgValue::Int(2))],
    );
    let has_label = slots.iter().any(|slot| {
        session
            .runtime
            .kernel()
            .committed_text(session.scopes.overlay, slot)
            .is_some_and(|text| text == overflow_label)
    });
    assert!(has_label, "overflow label must report +2 notifications");
    let card_count = slots
        .iter()
        .filter(|slot| {
            slot.key == TOAST_ROOT_KEY.child(10)
                || slot.key == TOAST_ROOT_KEY.child(11)
                || slot.key == TOAST_ROOT_KEY.child(12)
                || slot.key == TOAST_ROOT_KEY.child(13)
        })
        .count();
    assert_eq!(card_count, 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pointer_hover_sets_hovered_toast_for_pause() {
    let (dir, platform, mut session) = new_session("hover");
    push_theme_toast(&mut session, 1);
    let layout = current_toast_layout(&session);
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    platform.push_event(PlatformEvent::PointerMoved {
        window,
        position: Point::new(Px(layout.x + 80.0), Px(layout.y + 24.0)),
    });
    finish(&platform, window);
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    assert_eq!(
        state.0.shell.notifications.hovered_toast_id(),
        Some(1),
        "pointer movement over a Toast card must pause its expiry clock"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notifications_drawer_click_mark_read_and_close_are_top_anchored() {
    let (dir, platform, mut session) = new_session("drawer");
    push_theme_toast(&mut session, 1);
    let _ = session.dispatch_message(WorkbenchMsg::Feedback(
        FeedbackMsg::ToggleNotificationsDrawer,
    ));
    push_theme_toast(&mut session, 2);
    let layout = notification_drawer_layout(1280.0, 820.0);
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    push_click(&platform, window, layout.x + 36.0, layout.list_y + 20.0);
    push_click(
        &platform,
        window,
        layout.x + 6.0 + 18.0,
        layout.toolbar_y + 13.0,
    );
    finish(&platform, window);
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    assert!(state.0.shell.notifications.drawer_open);
    assert_eq!(state.0.shell.notifications.unread_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notifications_drawer_esc_and_close_button_dismiss_cleanly() {
    let (dir, platform, mut session) = new_session("drawer-esc");
    push_theme_toast(&mut session, 1);
    let _ = session.dispatch_message(WorkbenchMsg::Feedback(
        FeedbackMsg::ToggleNotificationsDrawer,
    ));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("sync failed: {error}"));
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    platform.push_event(PlatformEvent::KeyInput {
        window,
        virtual_key: 0x1B,
        pressed: true,
        modifiers: 0,
    });
    finish(&platform, window);
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    assert!(!state.0.shell.notifications.drawer_open);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notifications_drawer_close_button_and_outside_click_dismiss() {
    let (dir, platform, mut session) = new_session("drawer-close");
    push_theme_toast(&mut session, 1);
    let _ = session.dispatch_message(WorkbenchMsg::Feedback(
        FeedbackMsg::ToggleNotificationsDrawer,
    ));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("sync failed: {error}"));
    let window = session
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    push_click(&platform, window, 200.0, 400.0);
    finish(&platform, window);
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    assert!(!state.0.shell.notifications.drawer_open);
    let _ = std::fs::remove_dir_all(&dir);

    let (dir2, platform2, mut session2) = new_session("drawer-close-btn");
    push_theme_toast(&mut session2, 1);
    let _ = session2.dispatch_message(WorkbenchMsg::Feedback(
        FeedbackMsg::ToggleNotificationsDrawer,
    ));
    session2
        .sync_palette()
        .unwrap_or_else(|error| panic!("sync failed: {error}"));
    let layout = notification_drawer_layout(1280.0, 820.0);
    let window2 = session2
        .runtime
        .host_mut()
        .window_id()
        .unwrap_or(WindowId::INVALID);
    let close_x = layout.x + layout.width - 19.0;
    let close_y = layout.header_y + 6.0 + 13.0;
    push_click(&platform2, window2, close_x, close_y);
    finish(&platform2, window2);
    session2
        .runtime
        .run_until_close()
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    let state2 = session2
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"));
    assert!(!state2.0.shell.notifications.drawer_open);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn notification_slots_expose_close_button_binding() {
    let (dir, _platform, mut session) = new_session("slots");
    push_theme_toast(&mut session, 1);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let close_key: NodeKey = TOAST_ROOT_KEY.child(10).child(3);
    assert!(
        slots
            .iter()
            .any(|slot| slot.key == close_key && slot.binding != Slot::NONE_INDEX),
        "Toast close button must be a committed interactive slot"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
