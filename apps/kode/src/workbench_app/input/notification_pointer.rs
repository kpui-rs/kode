// @author kongweiguang
#![deny(unsafe_code)]

//! Notification overlay pointer routing: Toast hover pause/resume and drawer dismissal.

use kpui::platform::PlatformEvent;
use kpui::prelude::{EventCtx, Point, Px};

use crate::workbench_app::emit::overlays::toasts::{
    pointer_inside_drawer, pointer_over_notification_overlay as overlay_hit, update_hovered_toast,
};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::feedback::current_epoch_ms;

/// Closes the Notifications drawer on outside clicks and tracks Toast hover pause/resume.
pub(super) fn sync_notification_overlay_pointer(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
    ctx: &EventCtx<'_>,
) -> bool {
    let mut changed = false;
    if let PlatformEvent::PointerButton {
        button: kpui::platform::PointerButton::Primary,
        pressed: true,
        position,
        ..
    } = event
        && state.shell.notifications.drawer_open
        && !pointer_inside_drawer(ctx, *position)
    {
        state.shell.notifications.drawer_open = false;
        changed = true;
    }
    let now = current_epoch_ms();
    match event {
        PlatformEvent::PointerMoved { position, .. } => {
            changed |= update_hovered_toast(state, ctx, *position, now);
        }
        PlatformEvent::PointerLeft { .. }
        | PlatformEvent::PointerCaptureLost { .. }
        | PlatformEvent::Focused { focused: false, .. } => {
            changed |= state.shell.notifications.update_hover(None, now);
        }
        _ => {}
    }
    changed
}

/// Reports whether `pt` hits a Toast card, Toast stack, or the Notifications drawer overlay.
pub(super) fn pointer_over_notification_overlay(ctx: &EventCtx<'_>, pt: Point<Px>) -> bool {
    overlay_hit(ctx, pt)
}

/// Closes the Notifications drawer if open, reporting whether it consumed the dismissal.
///
/// This is the single owner of drawer dismissal used whenever an Escape reaches the base
/// workspace layer, so both the direct-event and committed-`EventCtx` input paths agree.
pub(super) fn close_drawer(state: &mut WorkbenchState) -> bool {
    if state.shell.notifications.drawer_open {
        state.shell.notifications.drawer_open = false;
        true
    } else {
        false
    }
}

/// Closes the Notifications drawer on Escape when no higher modal consumed the key first.
pub(super) fn escape_closes_drawer(state: &mut WorkbenchState, event: &PlatformEvent) -> bool {
    if matches!(
        event,
        PlatformEvent::KeyInput {
            virtual_key: 0x1B,
            pressed: true,
            ..
        }
    ) {
        return close_drawer(state);
    }
    false
}
