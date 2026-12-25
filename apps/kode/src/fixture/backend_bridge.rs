// @author kongweiguang
#![deny(unsafe_code)]

//! Shared live render-backend preference and fallback notice channel between app and host.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kpui::host::RenderBackendPreference;

/// UI-thread bridge carrying Settings backend requests and host switch notices.
#[derive(Clone, Debug, Default)]
pub(crate) struct BackendBridge {
    desired: Rc<Cell<RenderBackendPreference>>,
    notice: Rc<RefCell<Option<String>>>,
}

impl BackendBridge {
    /// Publishes the latest backend preference requested by Settings.
    pub(crate) fn set_desired(&self, pref: RenderBackendPreference) {
        self.desired.set(pref);
    }

    /// Returns the latest backend preference requested by Settings.
    pub(crate) fn desired(&self) -> RenderBackendPreference {
        self.desired.get()
    }

    /// Stores a one-shot switch or fallback diagnostic message for UI display.
    pub(crate) fn set_notice(&self, message: String) {
        if let Ok(mut slot) = self.notice.try_borrow_mut() {
            *slot = Some(message);
        }
    }

    /// Consumes the latest pending switch or fallback notice, if any.
    #[allow(dead_code, reason = "Consumed by UI statusbar/toast notifications")]
    pub(crate) fn take_notice(&self) -> Option<String> {
        self.notice
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take())
    }
}
