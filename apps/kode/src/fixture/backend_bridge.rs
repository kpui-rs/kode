// @author kongweiguang
#![deny(unsafe_code)]

//! Shared live render-backend preference and fallback notice channel between app and host.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use kpui::host::RenderBackendPreference;

/// Default display lifetime for one-shot backend switch and fallback toast notices.
const NOTICE_TTL: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
struct TimedNotice {
    message: String,
    expires_at: Instant,
}

/// UI-thread bridge carrying Settings backend requests and host switch notices.
#[derive(Clone, Debug, Default)]
pub(crate) struct BackendBridge {
    desired: Rc<Cell<RenderBackendPreference>>,
    notice: Rc<RefCell<Option<TimedNotice>>>,
    notice_pending: Rc<Cell<bool>>,
    recovery: super::runtime_recovery::RecoveryBridge,
}

impl BackendBridge {
    /// Shares overlay recovery requests with the application event hook.
    pub(crate) fn recovery(&self) -> super::runtime_recovery::RecoveryBridge {
        self.recovery.clone()
    }

    /// Publishes the latest backend preference requested by Settings.
    pub(crate) fn set_desired(&self, pref: RenderBackendPreference) {
        self.desired.set(pref);
    }

    /// Returns the latest backend preference requested by Settings.
    pub(crate) fn desired(&self) -> RenderBackendPreference {
        self.desired.get()
    }

    /// Stores a one-shot switch or fallback diagnostic message for UI toast display.
    pub(crate) fn set_notice(&self, message: String) {
        if let Ok(mut slot) = self.notice.try_borrow_mut() {
            *slot = Some(TimedNotice {
                message,
                expires_at: Instant::now() + NOTICE_TTL,
            });
            self.notice_pending.set(true);
        }
    }

    /// Returns the active notice while within [`NOTICE_TTL`], clearing expired entries.
    pub(crate) fn active_notice(&self) -> Option<String> {
        let mut slot = self.notice.try_borrow_mut().ok()?;
        let active = slot.as_ref()?;
        if Instant::now() <= active.expires_at {
            Some(active.message.clone())
        } else {
            *slot = None;
            None
        }
    }

    /// Returns each newly published notice once so the app can enqueue a visible toast.
    pub(crate) fn take_pending_notice(&self) -> Option<String> {
        self.notice_pending.replace(false).then(|| self.active_notice()).flatten()
    }

    /// Consumes the latest pending switch or fallback notice, if any.
    #[allow(dead_code, reason = "Explicit destructive drain helper for callers/tests")]
    pub(crate) fn take_notice(&self) -> Option<String> {
        self.notice
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take().map(|entry| entry.message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_exposes_active_notice_and_drains_cleanly() {
        let bridge = BackendBridge::default();
        assert_eq!(bridge.active_notice(), None);
        bridge.set_notice("CPU ready".to_owned());
        assert_eq!(bridge.active_notice().as_deref(), Some("CPU ready"));
        assert_eq!(bridge.take_pending_notice().as_deref(), Some("CPU ready"));
        assert_eq!(bridge.take_pending_notice(), None);
        assert_eq!(bridge.take_notice().as_deref(), Some("CPU ready"));
        assert_eq!(bridge.active_notice(), None);
    }
}
