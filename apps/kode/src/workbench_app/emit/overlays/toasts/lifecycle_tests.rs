// @author kongweiguang
#![deny(unsafe_code)]

//! Store lifecycle, TTL, hover-pause, cap, and layout unit tests for Toast notifications.

use super::layout::{
    DRAWER_ROW_H_PX, TOAST_CLOSE_PX, TOAST_ICON_PX, TOAST_MIN_WIDTH_PX, TOAST_PAD_X_PX,
    TOAST_ROW_GAP_PX, ToastAnchor, notification_drawer_layout, toast_stack_layout,
};
use crate::workbench_app::chrome::tokens::{
    NOTIFICATION_DRAWER_WIDTH_PX as DRAWER_WIDTH_PX, STATUS_HEIGHT, STRIPE_W, TOAST_WIDTH_PX,
    TOP_BAR,
};
use crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis;
use crate::workbench_app::services::notifications::{
    MAX_VISIBLE_TOASTS, NotificationRequest, NotificationStore, TOAST_INFO_EXPIRE_MS,
    TOAST_WARN_EXPIRE_MS, ToastAction, ToastSeverity,
};

fn request(
    severity: ToastSeverity,
    title: &str,
    body: &str,
    actions: Vec<ToastAction>,
) -> NotificationRequest {
    NotificationRequest {
        progress_key: None,
        severity,
        title: title.to_owned(),
        body: body.to_owned(),
        progress: None,
        actions,
        source: "Test",
    }
}

#[test]
fn info_and_success_expire_after_4s_warning_after_6s_error_and_actions_stay_sticky() {
    let mut store = NotificationStore::new();
    let info = store.push(
        request(ToastSeverity::Info, "Info", "body", Vec::new()),
        1_000,
    );
    let success = store.push(
        request(ToastSeverity::Success, "Ok", "body", Vec::new()),
        1_000,
    );
    let warning = store.push(
        request(ToastSeverity::Warning, "Warn", "body", Vec::new()),
        1_000,
    );
    let error = store.push(
        request(ToastSeverity::Error, "Err", "body", Vec::new()),
        1_000,
    );
    let action = store.push(
        request(
            ToastSeverity::Info,
            "Action",
            "body",
            vec![ToastAction {
                label: "Retry".to_owned(),
                command_id: "kode.save".to_owned(),
                primary: true,
            }],
        ),
        1_000,
    );
    let active_ids = |store: &NotificationStore| -> Vec<u64> {
        store
            .visible_toasts()
            .0
            .into_iter()
            .map(|item| item.id)
            .collect()
    };
    assert_eq!(active_ids(&store).len(), MAX_VISIBLE_TOASTS);
    assert_eq!(store.tick(1_000 + TOAST_INFO_EXPIRE_MS - 1), 0);
    assert_eq!(store.tick(1_000 + TOAST_INFO_EXPIRE_MS), 2);
    let remaining = active_ids(&store);
    assert_eq!(remaining.len(), 3);
    assert!(!remaining.contains(&info));
    assert!(!remaining.contains(&success));
    assert!(remaining.contains(&warning));
    assert!(remaining.contains(&error));
    assert!(remaining.contains(&action));
    assert_eq!(store.tick(1_000 + TOAST_WARN_EXPIRE_MS - 1), 0);
    assert_eq!(store.tick(1_000 + TOAST_WARN_EXPIRE_MS), 1);
    let sticky = active_ids(&store);
    assert!(sticky.contains(&error));
    assert!(sticky.contains(&action));
    assert_eq!(store.tick(1_000 + TOAST_WARN_EXPIRE_MS + 60_000), 0);
    assert_eq!(store.visible_toasts().0.len(), 2);
}

#[test]
fn hover_pauses_expiry_and_resumes_remaining_time_after_leave() {
    let mut store = NotificationStore::new();
    let id = store.push(
        request(ToastSeverity::Info, "Info", "body", Vec::new()),
        1_000,
    );
    assert!(store.update_hover(Some(id), 3_000));
    assert_eq!(store.tick(10_000), 0);
    assert!(store.update_hover(None, 10_000));
    assert_eq!(store.tick(11_999), 0);
    assert_eq!(store.tick(12_000), 1);
    assert!(store.visible_toasts().0.is_empty());
}

#[test]
fn dismiss_removes_active_card_and_marks_history_read() {
    let mut store = NotificationStore::new();
    let id = store.push(request(ToastSeverity::Error, "Err", "boom", Vec::new()), 10);
    assert!(store.dismiss(id));
    assert!(store.visible_toasts().0.is_empty());
    assert_eq!(store.unread_count(), 0);
    assert!(!store.dismiss(id));
}

#[test]
fn toast_stack_caps_at_four_and_reports_overflow_count() {
    let mut store = NotificationStore::new();
    for index in 0..6 {
        let _ = store.push(
            request(
                ToastSeverity::Info,
                &format!("Title {index}"),
                "body",
                Vec::new(),
            ),
            100 + index,
        );
    }
    let (visible, overflow) = store.visible_toasts();
    assert_eq!(visible.len(), MAX_VISIBLE_TOASTS);
    assert_eq!(overflow, 2);
}

#[test]
fn toast_stack_origin_stays_bottom_right_and_clamps_narrow_viewport() {
    let mut store = NotificationStore::new();
    for index in 0..5 {
        let _ = store.push(
            request(
                ToastSeverity::Info,
                &format!("T{index}"),
                "Body",
                Vec::new(),
            ),
            100 + index,
        );
    }
    let (visible, overflow) = store.visible_toasts();
    let wide = toast_stack_layout(
        1280.0,
        720.0,
        &visible,
        overflow > 0,
        ToastAnchor::BottomRight,
    );
    assert!(wide.x > 800.0 && wide.x + wide.width <= 1280.0);
    assert!(wide.y > 300.0);
    assert!((wide.width - TOAST_WIDTH_PX).abs() < 0.01);
    let narrow = toast_stack_layout(
        420.0,
        700.0,
        &visible,
        overflow > 0,
        ToastAnchor::BottomRight,
    );
    assert!(narrow.x >= 12.0);
    assert!(narrow.x + narrow.width <= 420.0);
    assert!(narrow.width <= 396.01);
    assert!(narrow.width >= TOAST_MIN_WIDTH_PX);
}

#[test]
fn settings_modal_keeps_toasts_bottom_right_clear_of_close_button() {
    let mut store = NotificationStore::new();
    let _ = store.push(request(ToastSeverity::Error, "Err", "boom", Vec::new()), 10);
    let (visible, overflow) = store.visible_toasts();
    let toast = toast_stack_layout(
        1280.0,
        820.0,
        &visible,
        overflow > 0,
        ToastAnchor::BottomRight,
    );
    assert!(toast.x > 800.0 && toast.x + toast.width <= 1280.0);
    assert!(toast.y > TOP_BAR + 8.0);
    assert!(toast.y + toast.height <= 820.0 - STATUS_HEIGHT - 10.0 + 0.01);

    // Settings modal is max 960x640 centered inside 1280x820 -> top-right close X sits in this box.
    let modal_right = (1280.0 + 960.0) * 0.5;
    let modal_top = (820.0 - 640.0) * 0.5;
    let close_x0 = modal_right - 34.0;
    let close_y0 = modal_top + 5.0;
    let close_x1 = modal_right - 6.0;
    let close_y1 = modal_top + 31.0;
    let intersects = toast.x < close_x1
        && toast.x + toast.width > close_x0
        && toast.y < close_y1
        && toast.y + toast.height > close_y0;
    assert!(
        !intersects,
        "bottom-right toast {toast:?} must never intersect Settings modal close button"
    );
}

#[test]
fn bottom_drawer_places_toast_stack_above_terminal_toolbar() {
    let mut store = NotificationStore::new();
    let _ = store.push(request(ToastSeverity::Info, "Info", "body", Vec::new()), 10);
    let (visible, overflow) = store.visible_toasts();
    let layout = toast_stack_layout(
        1280.0,
        820.0,
        &visible,
        overflow > 0,
        ToastAnchor::AboveDrawer(240.0),
    );
    let drawer_top = 820.0 - STATUS_HEIGHT - 240.0;
    assert!(layout.y + layout.height <= drawer_top);
}

#[test]
fn drawer_layout_anchors_header_and_toolbar_above_first_row() {
    let layout = notification_drawer_layout(1280.0, 820.0);
    assert!(layout.header_y < layout.toolbar_y);
    assert!(layout.toolbar_y < layout.list_y);
    assert!(layout.list_y + DRAWER_ROW_H_PX <= layout.list_y + layout.list_height);
    assert!(layout.x + layout.width <= 1280.0 - STRIPE_W);
    assert!((layout.width - DRAWER_WIDTH_PX).abs() < 0.01);
}

#[test]
fn long_toast_title_and_body_truncate_with_ellipsis_within_budget() {
    let long_path = format!("C:\\workspace\\{}", "nested\\".repeat(40));
    let width =
        TOAST_WIDTH_PX - TOAST_PAD_X_PX - 2.0 * TOAST_ROW_GAP_PX - TOAST_ICON_PX - TOAST_CLOSE_PX;
    let elided = truncate_prefix_with_ellipsis(&long_path, width, 12.5);
    assert!(elided.ends_with('…'));
    assert!(crate::workbench_app::font_metrics::text_width_px(&elided, 12.5) <= width + 0.01);
}

#[test]
fn feedback_route_roundtrips_dismiss_action_and_drawer_close() {
    let dismiss = crate::workbench_app::messages::feedback::FeedbackMsg::DismissToast(42).encode();
    assert_eq!(
        crate::workbench_app::messages::feedback::FeedbackMsg::decode(dismiss),
        crate::workbench_app::messages::feedback::FeedbackMsg::DismissToast(42)
    );
    let action = crate::workbench_app::messages::feedback::FeedbackMsg::InvokeToastAction {
        toast_id: 7,
        action_index: 3,
    }
    .encode();
    assert_eq!(
        crate::workbench_app::messages::feedback::FeedbackMsg::decode(action),
        crate::workbench_app::messages::feedback::FeedbackMsg::InvokeToastAction {
            toast_id: 7,
            action_index: 3
        }
    );
    assert_eq!(
        crate::workbench_app::messages::feedback::FeedbackMsg::decode(
            crate::workbench_app::messages::feedback::FeedbackMsg::CloseNotificationsDrawer
                .encode()
        ),
        crate::workbench_app::messages::feedback::FeedbackMsg::CloseNotificationsDrawer
    );
}

#[test]
fn toast_action_reducer_executes_command_and_dismisses_card() {
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::messages::feedback::{FeedbackMsg, reduce_feedback};
    use kpui::prelude::WindowId;
    use std::cell::RefCell;
    use std::num::NonZeroU32;
    use std::rc::Rc;
    let dir = std::env::temp_dir().join(format!("kode-b0-action-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
    let controller =
        KodeWorkbench::new(&dir).unwrap_or_else(|error| panic!("controller failed: {error}"));
    let mut state = WorkbenchState::new(
        Rc::new(RefCell::new(controller)),
        WindowId::new(1, NonZeroU32::MIN),
    );
    let id = state.shell.notifications.push(
        NotificationRequest {
            progress_key: None,
            severity: ToastSeverity::Warning,
            title: "Action needed".to_owned(),
            body: "Retry now".to_owned(),
            progress: None,
            actions: vec![ToastAction {
                label: "Retry".to_owned(),
                command_id: "kode.missing-command".to_owned(),
                primary: true,
            }],
            source: "Test",
        },
        100,
    );
    reduce_feedback(
        &mut state,
        FeedbackMsg::InvokeToastAction {
            toast_id: id,
            action_index: 0,
        },
    )
    .unwrap_or_else(|error| panic!("reduce failed: {error}"));
    assert!(state.shell.notifications.visible_toasts().0.is_empty());
    assert!(state.shell.notice.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
