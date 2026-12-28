// @author kongweiguang
#![deny(unsafe_code)]

//! Live Toast expiry tick and one-shot background wakeup arming.

use std::cell::Cell;

use kpui::prelude::WindowId;

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::feedback::{current_epoch_ms, tick_notifications};

/// Advances live Toast expiry on host idle/wake ticks and reports whether cards changed.
pub(crate) fn tick_toasts(
    state: &mut WorkbenchState,
    reset_deadline: bool,
    armed: &Cell<Option<u64>>,
) -> bool {
    if reset_deadline {
        armed.set(None);
    }
    tick_notifications(state, current_epoch_ms())
}

/// Arms one background wakeup at the earliest Toast expiry so idle windows still auto-dismiss.
pub(crate) fn arm_toast_expiry_wake(
    window_id: WindowId,
    state: &WorkbenchState,
    armed: &Cell<Option<u64>>,
) {
    let deadline = state.shell.notifications.next_expiry_ms();
    if armed.get() == deadline {
        return;
    }
    armed.set(deadline);
    let Some(deadline) = deadline else {
        return;
    };
    if !window_id.is_defined() {
        return;
    }
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.wake_handle());
    let Some(wake) = wake else {
        return;
    };
    let delay_ms = deadline.saturating_sub(current_epoch_ms());
    let _ = std::thread::Builder::new()
        .name("kode-toast-expiry".to_owned())
        .spawn(move || {
            if delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            wake.notify();
        });
}
