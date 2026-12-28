// @author kongweiguang
#![deny(unsafe_code)]

//! Shared handles for transient LSP jobs across workbench state snapshots.

use std::sync::{Arc, Mutex};

use crate::workbench_app::lsp::real_ops::async_aux::AsyncAux;
use crate::workbench_app::lsp::real_ops::async_navigation::{AsyncNavigation, InteractionSlot};

use super::LspBridge;

pub(super) type InteractionSlots = Arc<Mutex<AsyncNavigation>>;
pub(super) type AuxSlots = Arc<Mutex<AsyncAux>>;

/// Creates independent hover and navigation slots for this workbench.
pub(super) fn interaction_slots() -> InteractionSlots {
    Arc::new(Mutex::new(AsyncNavigation::default()))
}

/// Creates the remaining feature slots for this workbench.
pub(super) fn auxiliary_slots() -> AuxSlots {
    Arc::new(Mutex::new(AsyncAux::default()))
}

impl LspBridge {
    /// Shares the short-lived UI-side slot state with the request dispatcher.
    pub(crate) fn interaction_slots(&self) -> InteractionSlots {
        Arc::clone(&self.interactions)
    }

    /// Shares auxiliary feature slots without coupling them to navigation.
    pub(crate) fn auxiliary_slots(&self) -> AuxSlots {
        Arc::clone(&self.auxiliary)
    }

    /// Cancels hover work immediately without touching the navigation slot.
    pub(super) fn cancel_hover_request(&self) {
        self.interactions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancel(InteractionSlot::Hover);
    }

    /// Cancels an in-flight navigation request while leaving the hover slot untouched.
    pub(crate) fn cancel_navigation_request(&self) {
        self.interactions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancel(InteractionSlot::Navigation);
    }

    /// Cancels every feature slot when the workspace or server is replaced.
    pub(super) fn cancel_all_async(&self) {
        self.interactions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancel_all();
        self.auxiliary
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancel_all();
    }
}
